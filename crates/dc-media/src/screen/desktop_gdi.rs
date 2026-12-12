#![allow(unsafe_code)]

use crate::{Error, Result};
use std::mem::size_of;
use std::ptr::NonNull;
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC,
            CreateDCW, CreateDIBSection, DEVMODEW, DIB_RGB_COLORS, DM_PELSHEIGHT, DM_PELSWIDTH,
            DM_POSITION, DeleteDC, DeleteObject, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW,
            GdiFlush, GetDeviceCaps, GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, HMONITOR, HORZRES,
            MONITORINFOEXW, SRCCOPY, SelectObject, VERTRES,
        },
    },
    core::{PCWSTR, w},
};

pub(super) struct DesktopGdi {
    monitor: HMONITOR,
    bounds: MonitorBounds,
    width: i32,
    height: i32,
    display: OwnedDc,
    dib: Dib,
}

unsafe impl Send for DesktopGdi {}

impl DesktopGdi {
    pub(super) fn new(monitor: HMONITOR) -> Result<Self> {
        let bounds = monitor_bounds(monitor)?;
        let (width, height) = physical_dimensions(&bounds)?;
        let display = OwnedDc::new(
            unsafe {
                CreateDCW(
                    w!("DISPLAY"),
                    PCWSTR(bounds.device.as_ptr()),
                    PCWSTR::null(),
                    None,
                )
            },
            "open the selected display",
        )?;
        let dimensions = unsafe {
            (
                GetDeviceCaps(Some(display.0), HORZRES),
                GetDeviceCaps(Some(display.0), VERTRES),
            )
        };
        if dimensions != (width, height) {
            return Err(Error::unavailable(
                "The GDI display context does not match the selected monitor",
            ));
        }
        let dib = Dib::new(Some(display.0), width, height)?;
        Ok(Self {
            monitor,
            bounds,
            width,
            height,
            display,
            dib,
        })
    }

    pub(super) fn size(&self) -> (u32, u32) {
        (self.width as u32, self.height as u32)
    }

    pub(super) fn origin(&self) -> (i32, i32) {
        (self.bounds.rect.left, self.bounds.rect.top)
    }

    pub(super) fn capture(&mut self) -> Result<&[u8]> {
        self.verify_monitor()?;
        unsafe {
            BitBlt(
                self.dib.dc.0,
                0,
                0,
                self.width,
                self.height,
                Some(self.display.0),
                0,
                0,
                SRCCOPY | CAPTUREBLT,
            )
        }
        .map_err(|error| failed("copy the selected display", error))?;
        self.dib.flush()?;
        self.verify_monitor()?;
        Ok(self.dib.opaque_pixels())
    }

    fn verify_monitor(&self) -> Result<()> {
        if monitor_bounds(self.monitor)? != self.bounds {
            return Err(Error::unavailable("The selected GDI display changed"));
        }
        Ok(())
    }
}

#[derive(PartialEq)]
struct MonitorBounds {
    device: [u16; 32],
    rect: RECT,
}

fn monitor_bounds(monitor: HMONITOR) -> Result<MonitorBounds> {
    if monitor.is_invalid() {
        return Err(Error::unavailable(
            "The selected display is no longer available",
        ));
    }
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) }.as_bool() {
        return Err(last_error("read the selected display"));
    }
    let device = info.szDevice;
    if device[0] == 0 || !device.contains(&0) {
        return Err(Error::unavailable(
            "The selected GDI display has no valid device name",
        ));
    }
    Ok(MonitorBounds {
        device,
        rect: info.monitorInfo.rcMonitor,
    })
}

fn physical_dimensions(bounds: &MonitorBounds) -> Result<(i32, i32)> {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    if !unsafe {
        EnumDisplaySettingsW(
            PCWSTR(bounds.device.as_ptr()),
            ENUM_CURRENT_SETTINGS,
            &mut mode,
        )
    }
    .as_bool()
    {
        return Err(last_error("read the selected display mode"));
    }
    if !mode
        .dmFields
        .contains(DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT)
    {
        return Err(Error::unavailable(
            "The selected GDI display mode has incomplete bounds",
        ));
    }
    let mode_position = unsafe { mode.Anonymous1.Anonymous2.dmPosition };
    matching_dimensions(
        bounds.rect,
        (mode_position.x, mode_position.y),
        (mode.dmPelsWidth, mode.dmPelsHeight),
    )
    .ok_or_else(|| {
        Error::unavailable("The GDI monitor bounds disagree with its physical display mode")
    })
}

fn matching_dimensions(
    rect: RECT,
    (x, y): (i32, i32),
    (width, height): (u32, u32),
) -> Option<(i32, i32)> {
    let width = i32::try_from(width).ok()?;
    let height = i32::try_from(height).ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    (x == rect.left
        && y == rect.top
        && x.checked_add(width)? == rect.right
        && y.checked_add(height)? == rect.bottom)
        .then_some((width, height))
}

struct OwnedDc(HDC);

impl OwnedDc {
    fn new(dc: HDC, action: &str) -> Result<Self> {
        if dc.is_invalid() {
            return Err(last_error(action));
        }
        Ok(Self(dc))
    }
}

impl Drop for OwnedDc {
    fn drop(&mut self) {
        let _ = unsafe { DeleteDC(self.0) };
    }
}

struct OwnedBitmap(HBITMAP);

impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
        }
    }
}

struct Dib {
    dc: OwnedDc,
    _bitmap: OwnedBitmap,
    previous: HGDIOBJ,
    pixels: NonNull<u8>,
    len: usize,
}

impl Dib {
    fn new(display: Option<HDC>, width: i32, height: i32) -> Result<Self> {
        let len = dib_len(width, height)
            .ok_or_else(|| Error::unavailable("Unsupported GDI display dimensions"))?;
        let dc = OwnedDc::new(
            unsafe { CreateCompatibleDC(display) },
            "create a memory context",
        )?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut raw_pixels = std::ptr::null_mut();
        let bitmap = OwnedBitmap(
            unsafe { CreateDIBSection(display, &info, DIB_RGB_COLORS, &mut raw_pixels, None, 0) }
                .map_err(|error| failed("create a capture bitmap", error))?,
        );
        let pixels = NonNull::<u8>::new(raw_pixels.cast())
            .ok_or_else(|| Error::unavailable("GDI returned a bitmap without pixel storage"))?;
        unsafe { pixels.as_ptr().write_bytes(0, len) };
        let previous = unsafe { SelectObject(dc.0, HGDIOBJ(bitmap.0.0)) };
        if previous.is_invalid() {
            return Err(last_error("select the capture bitmap"));
        }
        Ok(Self {
            dc,
            _bitmap: bitmap,
            previous,
            pixels,
            len,
        })
    }

    fn flush(&self) -> Result<()> {
        if !unsafe { GdiFlush() }.as_bool() {
            return Err(last_error("finish writing the capture bitmap"));
        }
        Ok(())
    }

    fn opaque_pixels(&mut self) -> &[u8] {
        let pixels = unsafe { std::slice::from_raw_parts_mut(self.pixels.as_ptr(), self.len) };
        for pixel in pixels.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
        pixels
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        let _ = unsafe { SelectObject(self.dc.0, self.previous) };
    }
}

fn dib_len(width: i32, height: i32) -> Option<usize> {
    let width = usize::try_from(width).ok()?;
    let height = usize::try_from(height).ok()?;
    let size = width.checked_mul(4)?.checked_mul(height)?;
    (size > 0 && size <= isize::MAX as usize).then_some(size)
}

fn last_error(action: &str) -> Error {
    failed(action, windows::core::Error::from_thread())
}

fn failed(action: &str, error: windows::core::Error) -> Error {
    Error::unavailable(format!("GDI capture could not {action}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{Foundation::COLORREF, Graphics::Gdi::SetPixelV};

    #[test]
    fn physical_display_bounds_include_negative_origins() {
        let display = RECT {
            left: -1920,
            top: -40,
            right: 0,
            bottom: 1040,
        };
        assert_eq!(
            matching_dimensions(display, (-1920, -40), (1920, 1080)),
            Some((1920, 1080))
        );
        assert_eq!(matching_dimensions(display, (0, -40), (1920, 1080)), None);
        assert_eq!(
            matching_dimensions(display, (-1920, -40), (1536, 864)),
            None
        );
        assert_eq!(dib_len(3, 2), Some(24));
        assert_eq!(dib_len(0, 2), None);
        assert_eq!(dib_len(i32::MAX, i32::MAX), None);
    }

    #[test]
    #[ignore = "requires a desktop monitor"]
    fn primary_monitor_is_copied_at_its_physical_size() {
        use windows::Win32::{
            Foundation::POINT,
            Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint},
        };

        let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
        let mut capture = DesktopGdi::new(monitor).unwrap();
        let (width, height) = capture.size();
        assert!(width > 0 && height > 0);
        let pixels = capture.capture().unwrap();
        assert_eq!(pixels.len(), width as usize * height as usize * 4);
        assert!(pixels.chunks_exact(4).all(|pixel| pixel[3] == 255));
    }

    #[test]
    fn memory_bitmap_preserves_top_down_bgra_and_initializes_alpha() {
        let mut dib = Dib::new(None, 1, 2).unwrap();
        assert!(unsafe { SetPixelV(dib.dc.0, 0, 0, COLORREF(0x000000ff)) }.as_bool());
        assert!(unsafe { SetPixelV(dib.dc.0, 0, 1, COLORREF(0x00ff0000)) }.as_bool());
        dib.flush().unwrap();
        assert_eq!(dib.opaque_pixels(), [0, 0, 255, 255, 255, 0, 0, 255]);
    }
}
