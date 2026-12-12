#![allow(unsafe_code)]

use super::capture::{BufferPool, Frame};
use super::desktop_cursor::CursorShape;
use crate::{Error, Result};
use std::sync::Arc;
use std::time::Instant;
use windows::{
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::{
                D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
                D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
                D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
                ID3D11Texture2D,
            },
            Dxgi::{
                Common::{
                    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_SAMPLE_DESC,
                },
                CreateDXGIFactory1, DXGI_ERROR_NOT_FOUND, DXGI_ERROR_UNSUPPORTED,
                DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTDUPL_POINTER_SHAPE_INFO,
                IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
            },
            Gdi::HMONITOR,
        },
    },
    core::Interface,
};

const FRAME_WAIT_MS: u32 = 50;
const MAX_POINTER_BYTES: u32 = 16 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub(super) enum DesktopStartError {
    #[error(transparent)]
    Unsupported(Error),
    #[error(transparent)]
    Initialization(#[from] Error),
}

pub(super) struct DesktopDuplication {
    duplication: IDXGIOutputDuplication,
    context: ID3D11DeviceContext,
    staging: ID3D11Texture2D,
    width: u32,
    height: u32,
    buffers: Arc<BufferPool>,
    cursor: Option<CursorShape>,
    pointer: Option<(i32, i32)>,
}

impl DesktopDuplication {
    pub(super) fn new(monitor: u64) -> std::result::Result<Self, DesktopStartError> {
        if monitor == 0 {
            return Err(Error::unavailable("The selected display is no longer available").into());
        }
        let (adapter, output) = find_output(HMONITOR(monitor as usize as _))?;
        let (device, context) = create_device(&adapter)?;
        let duplication =
            unsafe { output.DuplicateOutput(&device) }.map_err(desktop_start_error)?;
        let desc = unsafe { duplication.GetDesc() };
        if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY {
            return Err(
                Error::unavailable("Desktop Duplication requires an unrotated display").into(),
            );
        }
        let (width, height) = (desc.ModeDesc.Width, desc.ModeDesc.Height);
        if width == 0 || height == 0 || desc.ModeDesc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
            return Err(Error::unavailable(
                "Desktop Duplication returned an unsupported display mode",
            )
            .into());
        }
        let staging = staging_texture(&device, width, height)?;
        Ok(Self {
            duplication,
            context,
            staging,
            width,
            height,
            buffers: BufferPool::new(),
            cursor: None,
            pointer: None,
        })
    }

    pub(super) fn capture(&mut self, want: &impl Fn() -> bool) -> Result<Option<Frame>> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        match unsafe {
            self.duplication
                .AcquireNextFrame(FRAME_WAIT_MS, &mut info, &mut resource)
        } {
            Ok(()) => {}
            Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(error) => return Err(failed("acquire a desktop frame", error)),
        }
        let frame = AcquiredFrame(Some(&self.duplication));
        let at = Instant::now();
        if info.LastMouseUpdateTime != 0 {
            self.pointer = info.PointerPosition.Visible.as_bool().then_some((
                info.PointerPosition.Position.x,
                info.PointerPosition.Position.y,
            ));
        }
        if info.PointerShapeBufferSize != 0 {
            self.cursor = Some(read_pointer_shape(
                &self.duplication,
                info.PointerShapeBufferSize,
            )?);
        }

        if !want() {
            drop(resource);
            frame.release()?;
            return Ok(None);
        }
        let texture: ID3D11Texture2D = resource
            .as_ref()
            .ok_or_else(|| Error::unavailable("Desktop Duplication returned no desktop texture"))?
            .cast()
            .map_err(|error| failed("read the desktop texture", error))?;
        let mut texture_desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut texture_desc) };
        if (texture_desc.Width, texture_desc.Height) != (self.width, self.height)
            || texture_desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
            || texture_desc.MipLevels != 1
            || texture_desc.ArraySize != 1
            || texture_desc.SampleDesc.Count != 1
            || texture_desc.SampleDesc.Quality != 0
        {
            return Err(Error::unavailable(
                "The Desktop Duplication display mode changed",
            ));
        }
        unsafe { self.context.CopyResource(&self.staging, &texture) };
        let mut picture = read_staging(
            &self.context,
            &self.staging,
            (self.width, self.height),
            &self.buffers,
            at,
        )?;
        drop(texture);
        drop(resource);
        frame.release()?;

        if let (Some(cursor), Some((x, y))) = (&self.cursor, self.pointer) {
            cursor.draw(&mut picture.data, self.width, self.height, x, y);
        }
        Ok(Some(picture))
    }
}

struct AcquiredFrame<'a>(Option<&'a IDXGIOutputDuplication>);

impl AcquiredFrame<'_> {
    fn release(mut self) -> Result<()> {
        if let Some(duplication) = self.0.take() {
            unsafe { duplication.ReleaseFrame() }
                .map_err(|error| failed("release the desktop frame", error))?;
        }
        Ok(())
    }
}

impl Drop for AcquiredFrame<'_> {
    fn drop(&mut self) {
        if let Some(duplication) = self.0.take() {
            let _ = unsafe { duplication.ReleaseFrame() };
        }
    }
}

struct MappedStaging<'a> {
    context: &'a ID3D11DeviceContext,
    texture: &'a ID3D11Texture2D,
}

impl Drop for MappedStaging<'_> {
    fn drop(&mut self) {
        unsafe { self.context.Unmap(self.texture, 0) };
    }
}

fn find_output(monitor: HMONITOR) -> Result<(IDXGIAdapter1, IDXGIOutput1)> {
    let factory = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }
        .map_err(|error| failed("read the graphics adapters", error))?;
    for adapter_index in 0.. {
        let adapter = match unsafe { factory.EnumAdapters1(adapter_index) } {
            Ok(adapter) => adapter,
            Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(error) => return Err(failed("read the graphics adapter", error)),
        };
        for output_index in 0.. {
            let output = match unsafe { adapter.EnumOutputs(output_index) } {
                Ok(output) => output,
                Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(error) => return Err(failed("read the display output", error)),
            };
            let desc = unsafe { output.GetDesc() }
                .map_err(|error| failed("read the display description", error))?;
            if desc.Monitor != monitor || !desc.AttachedToDesktop.as_bool() {
                continue;
            }
            let output = output
                .cast()
                .map_err(|error| failed("open the display output", error))?;
            return Ok((adapter, output));
        }
    }
    Err(Error::unavailable(
        "The selected display is no longer available",
    ))
}

fn create_device(adapter: &IDXGIAdapter1) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut device = None;
    let mut context = None;
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }
    .map_err(|error| failed("create a device for the selected display", error))?;
    device
        .zip(context)
        .ok_or_else(|| Error::unavailable("Desktop Duplication returned no graphics device"))
}

fn staging_texture(device: &ID3D11Device, width: u32, height: u32) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    let mut staging = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut staging)) }
        .map_err(|error| failed("allocate the desktop staging texture", error))?;
    staging.ok_or_else(|| Error::unavailable("Desktop Duplication returned no staging texture"))
}

fn row_layout(width: u32, height: u32, pitch: usize) -> Option<(usize, usize, usize)> {
    let row_bytes = (width as usize).checked_mul(4)?;
    let rows = height as usize;
    if row_bytes == 0 || rows == 0 || pitch < row_bytes {
        return None;
    }
    let packed_bytes = row_bytes.checked_mul(rows)?;
    let mapped_bytes = pitch.checked_mul(rows - 1)?.checked_add(row_bytes)?;
    (mapped_bytes <= isize::MAX as usize).then_some((row_bytes, packed_bytes, mapped_bytes))
}

fn read_staging(
    context: &ID3D11DeviceContext,
    texture: &ID3D11Texture2D,
    (width, height): (u32, u32),
    buffers: &Arc<BufferPool>,
    at: Instant,
) -> Result<Frame> {
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe { context.Map(texture, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }
        .map_err(|error| failed("map the desktop staging texture", error))?;
    let _map = MappedStaging { context, texture };
    let pitch = mapped.RowPitch as usize;
    let (row_bytes, packed_bytes, _) = row_layout(width, height, pitch)
        .filter(|_| !mapped.pData.is_null())
        .ok_or_else(|| Error::unavailable("Desktop Duplication returned an invalid row pitch"))?;
    let mut data = buffers.take(packed_bytes);
    unsafe {
        copy_rows(
            &mut data,
            mapped.pData.cast(),
            height as usize,
            row_bytes,
            pitch,
        )
    };
    Ok(Frame {
        width,
        height,
        data,
        at,
        pool: Some(Arc::clone(buffers)),
    })
}

unsafe fn copy_rows(
    dest: &mut Vec<u8>,
    source: *const u8,
    rows: usize,
    row_bytes: usize,
    pitch: usize,
) {
    if pitch == row_bytes {
        dest.extend_from_slice(unsafe { std::slice::from_raw_parts(source, row_bytes * rows) });
    } else {
        for row in 0..rows {
            let bytes = unsafe { std::slice::from_raw_parts(source.add(row * pitch), row_bytes) };
            dest.extend_from_slice(bytes);
        }
    }
}

fn read_pointer_shape(duplication: &IDXGIOutputDuplication, size: u32) -> Result<CursorShape> {
    if size > MAX_POINTER_BYTES {
        return Err(Error::unavailable(
            "Desktop Duplication returned an oversized pointer shape",
        ));
    }
    let mut bytes = vec![0; size as usize];
    let mut info = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
    let mut needed = 0;
    unsafe {
        duplication.GetFramePointerShape(size, bytes.as_mut_ptr().cast(), &mut needed, &mut info)
    }
    .map_err(|error| failed("read the desktop pointer shape", error))?;
    if needed > size {
        return Err(Error::unavailable(
            "Desktop Duplication returned a truncated pointer shape",
        ));
    }
    bytes.truncate(needed as usize);
    CursorShape::new(info, bytes)
        .ok_or_else(|| Error::unavailable("Desktop Duplication returned an invalid pointer shape"))
}

fn failed(action: &str, error: windows::core::Error) -> Error {
    Error::unavailable(format!("Desktop Duplication could not {action}: {error}"))
}

fn desktop_start_error(error: windows::core::Error) -> DesktopStartError {
    let unsupported = error.code() == DXGI_ERROR_UNSUPPORTED;
    let error = failed("open the selected display", error);
    if unsupported {
        DesktopStartError::Unsupported(error)
    } else {
        DesktopStartError::Initialization(error)
    }
}

#[cfg(test)]
mod tests {
    use super::{copy_rows, row_layout};

    #[test]
    fn only_unsupported_display_capture_can_use_gdi() {
        use super::{DesktopStartError, desktop_start_error};
        use windows::Win32::Foundation::E_ACCESSDENIED;
        use windows::Win32::Graphics::Dxgi::{
            DXGI_ERROR_NOT_CURRENTLY_AVAILABLE, DXGI_ERROR_UNSUPPORTED,
        };

        assert!(matches!(
            desktop_start_error(windows::core::Error::from_hresult(DXGI_ERROR_UNSUPPORTED)),
            DesktopStartError::Unsupported(_)
        ));
        for code in [E_ACCESSDENIED, DXGI_ERROR_NOT_CURRENTLY_AVAILABLE] {
            assert!(matches!(
                desktop_start_error(windows::core::Error::from_hresult(code)),
                DesktopStartError::Initialization(_)
            ));
        }
    }

    #[test]
    fn row_layout_excludes_padding_after_the_final_row() {
        assert_eq!(row_layout(2, 3, 12), Some((8, 24, 32)));
        assert_eq!(row_layout(2, 3, 7), None);
        assert_eq!(row_layout(2, 0, 8), None);
        assert_eq!(row_layout(2, 2, usize::MAX), None);
    }

    #[test]
    fn copy_rows_omits_padding_without_cutting_pixels() {
        let padded = [1, 2, 3, 4, 99, 99, 5, 6, 7, 8];
        let mut packed = Vec::new();
        unsafe { copy_rows(&mut packed, padded.as_ptr(), 2, 4, 6) };
        assert_eq!(packed, [1, 2, 3, 4, 5, 6, 7, 8]);
        let mut tight = Vec::new();
        unsafe { copy_rows(&mut tight, packed.as_ptr(), 2, 4, 4) };
        assert_eq!(tight, packed);
    }
}
