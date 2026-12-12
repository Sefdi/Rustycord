//! The Windows calls: registry, shortcuts, processes, the folder picker and message boxes. The only `unsafe` in the crate.
#![allow(unsafe_code)]

use anyhow::{Context, Result, bail, ensure};
use std::ffi::{OsStr, OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_NOT_FOUND, ERROR_PATH_NOT_FOUND, HWND, LPARAM, TRUE,
};
use windows::Win32::Security::Credentials::{
    CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW, CredFree,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, IPersistFile,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_CREATE_KEY_DISPOSITION,
    REG_DWORD, REG_OPENED_EXISTING_KEY, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteValueW, RegOpenKeyExW,
    RegQueryInfoKeyW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, FileOpenDialog, IFileOpenDialog, IShellItem, IShellLinkW,
    KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHGetKnownFolderPath, SIGDN_FILESYSPATH,
    SLGP_RAWPATH, ShellExecuteW, ShellLink,
};
use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowThreadProcessId, IDYES, IsWindowVisible, MB_ICONERROR,
    MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_RETRYCANCEL, MB_YESNO, MESSAGEBOX_STYLE,
    MessageBoxW, PostMessageW, RegisterWindowMessageW, SW_SHOWNORMAL, WM_CLOSE,
};
use windows::core::{HRESULT, PCWSTR, PWSTR, w};

pub const WEBVIEW2_URL: &str = "https://developer.microsoft.com/microsoft-edge/webview2/";
const PUBLISHER: &str = "Sefdi";
const UNINSTALL_ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

pub fn local_app_data() -> Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .context("LOCALAPPDATA is not set")
}

fn known_folder(id: &windows::core::GUID) -> Result<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let text = OsString::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.0 as *const c_void));
        Ok(text.into())
    }
}

pub fn start_menu_dir() -> Result<PathBuf> {
    known_folder(&FOLDERID_Programs)
}

pub fn desktop_dir() -> Result<PathBuf> {
    known_folder(&FOLDERID_Desktop)
}

pub fn com_init() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

pub fn create_shortcut(link: &Path, target: &Path, work_dir: &Path) -> Result<()> {
    check_shortcut_destination(link, target)?;
    com_init();
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell.SetPath(PCWSTR(wide(target).as_ptr()))?;
        shell.SetWorkingDirectory(PCWSTR(wide(work_dir).as_ptr()))?;
        shell.SetDescription(PCWSTR(wide("Rustycord").as_ptr()))?;
        shell.SetIconLocation(PCWSTR(wide(target).as_ptr()), 0)?;
        // The toast notifier and the installed shortcut share this application identity.
        let properties: windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore =
            windows::core::Interface::cast(&shell)?;
        let mut app_id = windows::Win32::System::Com::StructuredStorage::PROPVARIANT::default();
        windows::Win32::System::Com::StructuredStorage::PropVariantChangeType(
            &mut app_id,
            &windows::Win32::System::Com::StructuredStorage::PROPVARIANT::from(
                crate::app_id::APP_ID,
            ),
            windows::Win32::System::Com::StructuredStorage::PVCHF_DEFAULT,
            windows::Win32::System::Variant::VT_LPWSTR,
        )?;
        properties.SetValue(
            &windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID,
            &app_id,
        )?;
        properties.Commit()?;
        let file: IPersistFile = windows::core::Interface::cast(&shell)?;
        if let Some(parent) = link.parent() {
            std::fs::create_dir_all(parent)?;
        }
        file.Save(PCWSTR(wide(link).as_ptr()), true)
            .with_context(|| format!("Could not create the shortcut {}", link.display()))?;
    }
    Ok(())
}

fn shortcut_owned_by(link: &Path, exe: &Path) -> Result<bool> {
    let metadata = std::fs::symlink_metadata(link)?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Ok(false);
    }
    com_init();
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = windows::core::Interface::cast(&shell)?;
        file.Load(
            PCWSTR(wide(link).as_ptr()),
            windows::Win32::System::Com::STGM_READ,
        )?;
        let mut target = vec![0; 32_768];
        shell.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        let Some(end) = target.iter().position(|&unit| unit == 0) else {
            return Ok(false);
        };
        let target = PathBuf::from(OsString::from_wide(&target[..end]));
        if !target.is_absolute() || !crate::paths::same_path(&target, exe) {
            return Ok(false);
        }
        let properties: windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore =
            windows::core::Interface::cast(&shell)?;
        let app_id =
            properties.GetValue(&windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID)?;
        Ok(windows::core::BSTR::try_from(&app_id)?.to_string() == crate::app_id::APP_ID)
    }
}

pub fn check_shortcut_destination(link: &Path, exe: &Path) -> Result<()> {
    match std::fs::symlink_metadata(link) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Ok(_) if shortcut_owned_by(link, exe).unwrap_or(false) => Ok(()),
        _ => bail!(
            "The shortcut {} is in use by another application or install.",
            link.display()
        ),
    }
}

pub fn remove_owned_shortcut(link: &Path, dir: &Path) {
    let folders: Vec<PathBuf> = start_menu_dir().into_iter().chain(desktop_dir()).collect();
    if crate::paths::shortcut_in_folders(link, &folders)
        && shortcut_owned_by(link, &dir.join("rustycord.exe")).unwrap_or(false)
    {
        let _ = std::fs::remove_file(link);
    }
}

pub struct UninstallEntry<'a> {
    pub version: &'a str,
    pub dir: &'a Path,
    pub size_kib: u32,
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn open_hkcu_key(subkey: &str, access: REG_SAM_FLAGS) -> windows::core::Result<Key> {
    let mut key = HKEY::default();
    unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(subkey).as_ptr()),
            None,
            access,
            &mut key,
        )
        .ok()?;
    }
    Ok(Key(key))
}

fn missing_registry_key(error: &windows::core::Error) -> bool {
    let code = error.code();
    code == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0)
        || code == HRESULT::from_win32(ERROR_PATH_NOT_FOUND.0)
}

fn uninstall_subkey(key_name: &str) -> Result<String> {
    ensure!(crate::paths::plain_name(key_name), "bad registry key name");
    Ok(format!(r"{UNINSTALL_ROOT}\{key_name}"))
}

fn uninstall_entry_matches(publisher: &str, location: &str, command: &str, dir: &Path) -> bool {
    let location = Path::new(location);
    let Some(exe) = command
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    else {
        return false;
    };
    let exe = Path::new(exe);
    publisher == PUBLISHER
        && location.is_absolute()
        && exe.is_absolute()
        && crate::paths::same_path(location, dir)
        && crate::paths::same_path(exe, &dir.join(crate::paths::UNINSTALLER))
}

fn owns_uninstall_entry(key: &Key, dir: &Path) -> bool {
    let publisher = registry_string(key, Some("Publisher"));
    let location = registry_string(key, Some("InstallLocation"));
    let command = registry_string(key, Some("UninstallString"));
    match (publisher, location, command) {
        (Some(publisher), Some(location), Some(command)) => {
            uninstall_entry_matches(&publisher, &location, &command, dir)
        }
        _ => false,
    }
}

pub fn check_uninstall_registration(key_name: &str, dir: &Path) -> Result<()> {
    match open_hkcu_key(&uninstall_subkey(key_name)?, KEY_READ) {
        Ok(key) if owns_uninstall_entry(&key, dir) => Ok(()),
        Ok(_) => {
            bail!("The Apps & features entry {key_name} belongs to another application or install.")
        }
        Err(error) if missing_registry_key(&error) => Ok(()),
        Err(error) => Err(error).context("Could not check the Apps & features entry"),
    }
}

fn set_string(key: &Key, name: &str, value: &str) -> Result<()> {
    let data = wide(value);
    let bytes: Vec<u8> = data.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    unsafe {
        RegSetValueExW(
            key.0,
            PCWSTR(wide(name).as_ptr()),
            None,
            REG_SZ,
            Some(&bytes),
        )
        .ok()?
    };
    Ok(())
}

fn set_dword(key: &Key, name: &str, value: u32) -> Result<()> {
    unsafe {
        RegSetValueExW(
            key.0,
            PCWSTR(wide(name).as_ptr()),
            None,
            REG_DWORD,
            Some(&value.to_le_bytes()),
        )
        .ok()?
    };
    Ok(())
}

/// The Apps & features entry (per user, no administrator rights).
pub fn register_uninstall(key_name: &str, entry: &UninstallEntry) -> Result<()> {
    let exe = entry.dir.join("rustycord.exe");
    let uninstaller = entry.dir.join(crate::paths::UNINSTALLER);
    let mut key = HKEY::default();
    let mut disposition = REG_CREATE_KEY_DISPOSITION::default();
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(uninstall_subkey(key_name)?).as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE,
            None,
            &mut key,
            Some(&mut disposition),
        )
        .ok()
        .context("Could not write the Apps & features entry")?;
    }
    let key = Key(key);
    ensure!(
        disposition != REG_OPENED_EXISTING_KEY || owns_uninstall_entry(&key, entry.dir),
        "The Apps & features entry {key_name} belongs to another application or install."
    );
    set_string(&key, "DisplayName", "Rustycord")?;
    set_string(&key, "DisplayVersion", entry.version)?;
    set_string(&key, "Publisher", PUBLISHER)?;
    set_string(&key, "InstallLocation", &entry.dir.display().to_string())?;
    set_string(&key, "DisplayIcon", &format!("{},0", exe.display()))?;
    set_string(
        &key,
        "UninstallString",
        &format!("\"{}\"", uninstaller.display()),
    )?;
    set_string(
        &key,
        "QuietUninstallString",
        &format!("\"{}\" --silent", uninstaller.display()),
    )?;
    set_dword(&key, "EstimatedSize", entry.size_kib)?;
    set_dword(&key, "NoModify", 1)?;
    set_dword(&key, "NoRepair", 1)?;
    Ok(())
}

pub fn unregister_uninstall(key_name: &str, dir: &Path) -> Result<()> {
    let path = uninstall_subkey(key_name)?;
    let key = match open_hkcu_key(&path, KEY_READ) {
        Ok(key) => key,
        Err(error) if missing_registry_key(&error) => return Ok(()),
        Err(error) => return Err(error).context("Could not check the Apps & features entry"),
    };
    if owns_uninstall_entry(&key, dir) {
        unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(wide(path).as_ptr())) }
            .ok()
            .context("Could not remove the Apps & features entry")?;
    }
    Ok(())
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const STARTUP_APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
/// The Run value the app's "open on startup" switch writes (`app/src/autostart.rs`).
const STARTUP_VALUE: &str = "rustycord";
const DISCORD_PROTOCOL_KEY: &str = r"Software\Classes\discord";
const DISCORD_COMMAND_KEY: &str = r"Software\Classes\discord\shell\open\command";

fn registry_string(key: &Key, value_name: Option<&str>) -> Option<String> {
    let name_wide = value_name.map(wide);
    let name_ptr = name_wide
        .as_ref()
        .map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));
    let mut length = 0;
    let mut kind = REG_VALUE_TYPE::default();
    unsafe {
        RegQueryValueExW(
            key.0,
            name_ptr,
            None,
            Some(&mut kind),
            None,
            Some(&mut length),
        )
        .ok()
        .ok()?;
        if kind != REG_SZ || length > 65_536 || length % 2 != 0 {
            return None;
        }
        let mut data = vec![0u8; length as usize];
        RegQueryValueExW(
            key.0,
            name_ptr,
            None,
            Some(&mut kind),
            Some(data.as_mut_ptr()),
            Some(&mut length),
        )
        .ok()
        .ok()?;
        if kind != REG_SZ || length % 2 != 0 {
            return None;
        }
        let units: Vec<u16> = data
            .get(..length as usize)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        let text = String::from_utf16(&units).ok()?;
        let text = text.trim_end_matches('\0');
        (!text.contains('\0')).then(|| text.to_owned())
    }
}

fn read_hkcu_string(subkey: &str, value_name: Option<&str>) -> Option<String> {
    registry_string(&open_hkcu_key(subkey, KEY_READ).ok()?, value_name)
}

/// The text of the Run value, if there is one.
fn startup_command() -> Option<String> {
    read_hkcu_string(RUN_KEY, Some(STARTUP_VALUE))
}

pub(crate) fn discord_protocol_values(
    exe: &Path,
) -> [(&'static str, Option<&'static str>, String); 4] {
    [
        (
            DISCORD_PROTOCOL_KEY,
            None,
            "URL:discord Protocol".to_owned(),
        ),
        (DISCORD_PROTOCOL_KEY, Some("URL Protocol"), String::new()),
        (
            r"Software\Classes\discord\DefaultIcon",
            None,
            format!("\"{}\",-1", exe.display()),
        ),
        (
            DISCORD_COMMAND_KEY,
            None,
            format!("\"{}\" --url -- \"%1\"", exe.display()),
        ),
    ]
}

fn delete_owned_value(subkey: &str, name: Option<&str>, expected: &str) {
    if let Ok(key) = open_hkcu_key(subkey, KEY_READ | KEY_WRITE)
        && registry_string(&key, name).as_deref() == Some(expected)
    {
        let name_wide = name.map(wide);
        let name_ptr = name_wide
            .as_ref()
            .map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
        unsafe {
            let _ = RegDeleteValueW(key.0, name_ptr);
        }
    }
}

fn delete_empty_key(subkey: &str) {
    let Ok(key) = open_hkcu_key(subkey, KEY_READ) else {
        return;
    };
    let (mut subkeys, mut values) = (0, 0);
    unsafe {
        if RegQueryInfoKeyW(
            key.0,
            None,
            None,
            None,
            Some(&mut subkeys),
            None,
            None,
            Some(&mut values),
            None,
            None,
            None,
            None,
        )
        .is_ok()
            && subkeys == 0
            && values == 0
        {
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(wide(subkey).as_ptr()));
        }
    }
}

pub fn remove_discord_protocol(dir: &Path) {
    let settings = discord_protocol_values(&dir.join("rustycord.exe"));
    if !settings
        .iter()
        .all(|(key, name, value)| read_hkcu_string(key, *name).as_ref() == Some(value))
    {
        return;
    }
    for (key, name, value) in settings.into_iter().rev() {
        delete_owned_value(key, name, &value);
    }
    for key in [
        DISCORD_COMMAND_KEY,
        r"Software\Classes\discord\shell\open",
        r"Software\Classes\discord\shell",
        r"Software\Classes\discord\DefaultIcon",
        DISCORD_PROTOCOL_KEY,
    ] {
        delete_empty_key(key);
    }
}

/// Whether a Run command starts an exe inside `dir` (the command's first, quoted part).
pub fn startup_command_is_in(command: &str, dir: &Path) -> bool {
    let command = command.trim();
    let exe = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(""),
        None => command.split(" --").next().unwrap_or(command),
    };
    let exe = Path::new(exe);
    exe.is_absolute() && crate::paths::same_path(exe, &dir.join("rustycord.exe"))
}

/// Removes the app's "open on startup" value when it starts the exe of the install being removed. A value that
/// starts something else (another copy) is left alone.
pub fn remove_startup_entry(dir: &Path) {
    let Some(command) = startup_command() else {
        return;
    };
    if !startup_command_is_in(&command, dir) {
        return;
    }
    for path in [RUN_KEY, STARTUP_APPROVED_KEY] {
        let mut key = HKEY::default();
        unsafe {
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide(path).as_ptr()),
                None,
                KEY_WRITE,
                &mut key,
            )
            .is_ok()
            {
                let key = Key(key);
                let _ = RegDeleteValueW(key.0, PCWSTR(wide(STARTUP_VALUE).as_ptr()));
            }
        }
    }
}

const DEFAULT_CREDENTIAL_SERVICES: [&str; 2] = ["rustycord", "rustycord-plugins"];

fn default_credential_target(target: &str) -> bool {
    let Some((service, entry)) = target.split_once('/') else {
        return false;
    };
    !entry.is_empty()
        && !entry.contains('/')
        && DEFAULT_CREDENTIAL_SERVICES
            .iter()
            .any(|expected| service.eq_ignore_ascii_case(expected))
}

struct CredentialList(*mut *mut CREDENTIALW);

impl Drop for CredentialList {
    fn drop(&mut self) {
        unsafe { CredFree(self.0.cast()) };
    }
}

pub fn forget_default_credentials() -> Result<()> {
    let not_found = HRESULT::from_win32(ERROR_NOT_FOUND.0);
    for service in DEFAULT_CREDENTIAL_SERVICES {
        let filter = wide(format!("{service}/*"));
        let mut count = 0;
        let mut credentials = std::ptr::null_mut();
        match unsafe { CredEnumerateW(PCWSTR(filter.as_ptr()), None, &mut count, &mut credentials) }
        {
            Ok(()) => {}
            Err(error) if error.code() == not_found => continue,
            Err(error) => return Err(error).context("Could not list Rustycord credentials"),
        }
        if credentials.is_null() {
            continue;
        }
        let credentials = CredentialList(credentials);
        let records = unsafe { std::slice::from_raw_parts(credentials.0, count as usize) };
        for &record in records {
            let Some(record) = (unsafe { record.as_ref() }) else {
                continue;
            };
            if record.Type != CRED_TYPE_GENERIC
                || record.TargetName.is_null()
                || record.UserName.is_null()
            {
                continue;
            }
            let owned =
                unsafe { record.UserName.to_string() }.is_ok_and(|user| user == "rustycord");
            let default_target = unsafe { record.TargetName.to_string() }
                .is_ok_and(|target| default_credential_target(&target));
            if owned && default_target {
                match unsafe { CredDeleteW(PCWSTR(record.TargetName.0), CRED_TYPE_GENERIC, None) } {
                    Ok(()) => {}
                    Err(error) if error.code() == not_found => {}
                    Err(error) => {
                        return Err(error).context("Could not remove Rustycord credentials");
                    }
                }
            }
        }
    }
    Ok(())
}

/// Whether the Microsoft Edge WebView2 Runtime is installed (machine-wide or per user).
pub fn webview2_present() -> bool {
    const GUID: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let places = [
        (
            HKEY_LOCAL_MACHINE,
            format!(r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{GUID}"),
        ),
        (
            HKEY_LOCAL_MACHINE,
            format!(r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{GUID}"),
        ),
        (
            HKEY_CURRENT_USER,
            format!(r"Software\Microsoft\EdgeUpdate\Clients\{GUID}"),
        ),
    ];
    places.iter().any(|(root, path)| {
        let mut key = HKEY::default();
        unsafe {
            if RegOpenKeyExW(*root, PCWSTR(wide(path).as_ptr()), None, KEY_READ, &mut key).is_err()
            {
                return false;
            }
            let key = Key(key);
            let mut buffer = [0u16; 64];
            let mut length = std::mem::size_of_val(&buffer) as u32;
            let read = RegQueryValueExW(
                key.0,
                PCWSTR(wide("pv").as_ptr()),
                None,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut length),
            );
            let units = (length as usize / 2).min(buffer.len());
            let version = String::from_utf16_lossy(&buffer[..units]);
            let version = version.trim_end_matches('\0');
            read.is_ok() && !version.is_empty() && version != "0.0.0.0"
        }
    })
}

/// A running process whose image name matches the one being looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Running {
    pub pid: u32,
    /// False when the image path could not be read, so it is not known to be the wanted exe.
    pub known: bool,
}

/// How one process relates to the exe being looked for.
#[derive(Debug, PartialEq, Eq)]
enum Match {
    Yes,
    No,
    /// The image path could not be read. Only a process named `rustycord.exe` counts as possibly ours.
    Unknown,
}

/// `image` is the process's full image path when it could be read; `name` its file name from the process list.
fn classify(image: Option<&Path>, name: &str, wanted: &Path) -> Match {
    match image {
        Some(image) if crate::paths::same_path(image, wanted) => Match::Yes,
        Some(_) => Match::No,
        None if name.eq_ignore_ascii_case("rustycord.exe") => Match::Unknown,
        None => Match::No,
    }
}

/// Processes running `exe`, by image path (case, slashes, `\\?\`, junctions and 8.3 names do not matter).
pub fn running(exe: &Path) -> Vec<Running> {
    let wanted_name = exe.file_name().unwrap_or_default().to_string_lossy();
    let mut found = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let name = String::from_utf16_lossy(
                &entry.szExeFile[..entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0)],
            );
            if name.eq_ignore_ascii_case(&wanted_name) || name.eq_ignore_ascii_case("rustycord.exe")
            {
                let image = image_path(entry.th32ProcessID);
                match classify(image.as_deref(), &name, exe) {
                    Match::Yes => found.push(Running {
                        pid: entry.th32ProcessID,
                        known: true,
                    }),
                    Match::Unknown => found.push(Running {
                        pid: entry.th32ProcessID,
                        known: false,
                    }),
                    Match::No => {}
                }
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

fn image_path(pid: u32) -> Option<PathBuf> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let read = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(process);
        read.ok()?;
        Some(PathBuf::from(OsString::from_wide(
            &buffer[..length as usize],
        )))
    }
}

/// Process ids that are running `exe`, or might be (see `Match::Unknown`).
pub fn running_pids(exe: &Path) -> Vec<u32> {
    running(exe)
        .into_iter()
        .map(|process| process.pid)
        .collect()
}

/// GPUI's hidden top-level dispatcher window (`gpui_windows/src/platform.rs`).
const GPUI_PLATFORM_WINDOW_CLASS: &str = "Zed::PlatformWindow";
/// GPUI's real application window class (`gpui_windows/src/window.rs`), including tray-hidden main windows.
const GPUI_APP_WINDOW_CLASS: &str = "Zed::Window";

/// Whether setup should post `WM_CLOSE` to a top-level window belonging to `rustycord.exe`.
///
/// Hidden helper/dispatcher windows (`Zed::PlatformWindow`, COM/IME helpers) must be skipped: sending `WM_CLOSE` to
/// `Zed::PlatformWindow` on older builds lets `DefWindowProcW` destroy GPUI's foreground task dispatcher, preventing
/// `cx.quit()` and single-instance acks from ever running. Real `Zed::Window` HWNDs are always included so a main
/// window hidden to the system tray still receives `rustycord.QuitForSetup` + `WM_CLOSE`.
fn should_close_window(class_name: &str, visible: bool) -> bool {
    if class_name.eq_ignore_ascii_case(GPUI_PLATFORM_WINDOW_CLASS) {
        return false;
    }
    if class_name.eq_ignore_ascii_case(GPUI_APP_WINDOW_CLASS) {
        return true;
    }
    visible
}

struct CloseScan<'a> {
    pids: &'a [u32],
    posted: usize,
}

unsafe extern "system" fn close_window(window: HWND, param: LPARAM) -> windows::core::BOOL {
    let scan = unsafe { &mut *(param.0 as *mut CloseScan<'_>) };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    if scan.pids.contains(&pid) {
        let mut class_buf = [0u16; 128];
        let class_len = unsafe { GetClassNameW(window, &mut class_buf) } as usize;
        let class_name = String::from_utf16_lossy(&class_buf[..class_len.min(class_buf.len())]);
        let visible = unsafe { IsWindowVisible(window).as_bool() };
        if !should_close_window(&class_name, visible) {
            return TRUE;
        }
        unsafe {
            // Newer clients distinguish setup shutdown from the caption's close-to-tray action.
            // WM_CLOSE remains for older clients and for windows without the tray hook.
            let quit = RegisterWindowMessageW(w!("rustycord.QuitForSetup"));
            if quit != 0 {
                let _ = PostMessageW(Some(window), quit, Default::default(), Default::default());
            }
            let _ = PostMessageW(
                Some(window),
                WM_CLOSE,
                Default::default(),
                Default::default(),
            );
        }
        scan.posted += 1;
    }
    TRUE
}

fn post_close_to_known(processes: &[Running]) -> usize {
    // Windows are only closed for processes known to run this exe; an unreadable one is waited for, never poked.
    let pids: Vec<u32> = processes
        .iter()
        .filter(|process| process.known)
        .map(|process| process.pid)
        .collect();
    if pids.is_empty() {
        return 0;
    }
    let mut scan = CloseScan {
        pids: &pids,
        posted: 0,
    };
    unsafe {
        let _ = EnumWindows(
            Some(close_window),
            LPARAM(&raw mut scan as isize),
        );
    }
    scan.posted
}

/// Asks the running copies of `exe` to close and waits up to `wait` for them to be gone. True when none is left.
pub fn ask_to_close(exe: &Path, wait: Duration) -> bool {
    let processes = running(exe);
    if processes.is_empty() {
        return true;
    }
    let mut posted = post_close_to_known(&processes);
    let mut last_post = Instant::now();
    let start = Instant::now();
    while start.elapsed() < wait {
        let alive = running(exe);
        if alive.is_empty() {
            return true;
        }
        // Retry promptly when a just-launched copy had not created its `Zed::Window` on the first scan, and once per
        // second thereafter in case another window opened during handover.
        if posted == 0 || last_post.elapsed() >= Duration::from_secs(1) {
            posted += post_close_to_known(&alive);
            last_post = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    running_pids(exe).is_empty()
}

/// The helper that deletes the uninstaller after the process that started it has exited. Paths and the pid come
/// through environment variables, never through the script text, so no character of a folder name is interpreted.
const SELF_DELETE_SCRIPT: &str = "$ErrorActionPreference = 'SilentlyContinue'; \
    try { Wait-Process -Id ([int]$env:RUSTYCORD_WAIT_PID) -Timeout 300 } catch {}; \
    for ($i = 0; $i -lt 40; $i++) { \
        if (-not (Test-Path -LiteralPath $env:RUSTYCORD_REMOVE_EXE)) { break }; \
        Remove-Item -LiteralPath $env:RUSTYCORD_REMOVE_EXE -Force -ErrorAction SilentlyContinue; \
        if (Test-Path -LiteralPath $env:RUSTYCORD_REMOVE_EXE) { Start-Sleep -Milliseconds 500 } }; \
    for ($i = 0; $i -lt 10; $i++) { \
        if (-not (Test-Path -LiteralPath $env:RUSTYCORD_REMOVE_DIR)) { break }; \
        if ([System.IO.Directory]::GetFileSystemEntries($env:RUSTYCORD_REMOVE_DIR).Length -gt 0) { break }; \
        try { [System.IO.Directory]::Delete($env:RUSTYCORD_REMOVE_DIR, $false); break } catch { Start-Sleep -Milliseconds 500 } }";

/// Starts the helper that deletes the running uninstaller and then its folder (when empty). Call it as the last act,
/// after any dialog has been answered: the helper waits for this process to exit, so the order no longer races a
/// slow answer. Retries cover a scanner that still holds the file.
pub fn delete_self_later(exe: &Path, dir: &Path) {
    if !exe.is_absolute()
        || !crate::paths::same_path(exe.parent().unwrap_or(exe), dir)
        || !exe
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(crate::paths::UNINSTALLER))
    {
        return;
    }
    let _ = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            SELF_DELETE_SCRIPT,
        ])
        .env("RUSTYCORD_WAIT_PID", std::process::id().to_string())
        .env("RUSTYCORD_REMOVE_EXE", exe)
        .env("RUSTYCORD_REMOVE_DIR", dir)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

pub fn launch(exe: &Path, dir: &Path) {
    let _ = std::process::Command::new(exe).current_dir(dir).spawn();
}

pub fn open_url(url: &str) {
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(wide("open").as_ptr()),
            PCWSTR(wide(url).as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub enum Kind {
    Info,
    Error,
    /// Yes/No, yes is the default. Returns true for yes.
    AskYes,
    /// Retry/Cancel. Returns true for retry.
    AskRetry,
}

pub fn message(owner: Option<HWND>, title: &str, text: &str, kind: Kind) -> bool {
    let style: MESSAGEBOX_STYLE = match kind {
        Kind::Info => MB_OK | MB_ICONINFORMATION,
        Kind::Error => MB_OK | MB_ICONERROR,
        Kind::AskYes => MB_YESNO | MB_ICONQUESTION,
        Kind::AskRetry => MB_RETRYCANCEL | MB_ICONINFORMATION,
    };
    let answer = unsafe {
        MessageBoxW(
            owner,
            PCWSTR(wide(text).as_ptr()),
            PCWSTR(wide(title).as_ptr()),
            style,
        )
    };
    match kind {
        Kind::AskYes => answer == IDYES,
        Kind::AskRetry => answer.0 == 4,
        _ => true,
    }
}

pub fn pick_folder(owner: HWND, start: &Path) -> Option<PathBuf> {
    com_init();
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
            .ok()?;
        dialog
            .SetTitle(PCWSTR(wide("Choose where to install Rustycord").as_ptr()))
            .ok()?;
        let existing = start.ancestors().find(|dir| dir.is_dir());
        if let Some(existing) = existing
            && let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(
                PCWSTR(wide(existing).as_ptr()),
                None,
            )
        {
            let _ = dialog.SetFolder(&item);
        }
        dialog.Show(Some(owner)).ok()?;
        let item = dialog.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = PathBuf::from(OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0 as *const c_void));
        Some(path)
    }
}

/// Puts `text` on the clipboard as Unicode text. Returns whether it worked.
pub fn copy_text(owner: HWND, text: &str) -> bool {
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    let data = wide(text);
    let bytes = data.len() * 2;
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return false;
        }
        let mut done = false;
        if EmptyClipboard().is_ok()
            && let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes)
        {
            let target = GlobalLock(memory);
            if target.is_null() {
                let _ = GlobalFree(Some(memory));
            } else {
                std::ptr::copy_nonoverlapping(
                    data.as_ptr().cast::<u8>(),
                    target.cast::<u8>(),
                    bytes,
                );
                let _ = GlobalUnlock(memory);
                // The clipboard owns the memory once this call succeeds.
                if SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memory.0))).is_ok() {
                    done = true;
                } else {
                    let _ = GlobalFree(Some(memory));
                }
            }
        }
        let _ = CloseClipboard();
        done
    }
}

/// Gives the window the dark caption: the immersive dark mode attribute (Windows 10 1809 and later), and on Windows 11
/// the caption, border and caption text colours, so the title bar and the body read as one surface. Where an
/// attribute is not supported the call fails and the system caption stays as it is.
pub fn dark_caption(hwnd: HWND, caption: u32, text: u32) {
    use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
    let set = |attribute: i32, value: u32| unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(attribute),
            (&value as *const u32).cast(),
            4,
        )
        .is_ok()
    };
    // 20 is the documented number; builds 17763 to 18985 only know 19.
    if !set(20, 1) {
        set(19, 1);
    }
    set(34, caption); // border colour
    set(35, caption); // caption colour
    set(36, text); // caption text colour
}

/// Requests rounded window corners on Windows 11 (`DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`).
/// Silently ignored on Windows 10 where the attribute is unavailable.
pub fn round_corners(hwnd: HWND) {
    use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
    let value: u32 = 2; // DWMWCP_ROUND
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(33),
            (&value as *const u32).cast(),
            4,
        );
    }
}

/// Reveals and raises `hwnd` in front of other windows without leaving it pinned always-on-top.
pub fn bring_to_front(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, SW_RESTORE, SW_SHOW, SWP_NOMOVE, SWP_NOSIZE,
        SetForegroundWindow, SetWindowPos, ShowWindow,
    };
    unsafe {
        let cmd = if IsIconic(hwnd).as_bool() {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        let _ = ShowWindow(hwnd, cmd);
        let flags = SWP_NOMOVE | SWP_NOSIZE;
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Waits briefly until `exe` has a running process (plus a short paint grace), so the updater splash
/// hands off seamlessly without a blank desktop flash.
pub fn wait_for_app_start(exe: &Path, max_wait: Duration) {
    let start = Instant::now();
    while start.elapsed() < max_wait {
        if !running_pids(exe).is_empty() {
            let remaining = max_wait.saturating_sub(start.elapsed());
            std::thread::sleep(remaining.min(Duration::from_millis(450)));
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

struct OwnedEvent(windows::Win32::Foundation::HANDLE);
unsafe impl Send for OwnedEvent {}
unsafe impl Sync for OwnedEvent {}
impl OwnedEvent {
    fn raw(&self) -> windows::Win32::Foundation::HANDLE {
        self.0
    }
}
impl Drop for OwnedEvent {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Single-installer kernel claim for one install directory. Releasing or killing the process frees the
/// named event immediately in the Windows kernel so an End-Tasked update never leaves a stale lockfile.
pub struct SetupLock {
    stop: std::sync::Arc<OwnedEvent>,
    _active: OwnedEvent,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl SetupLock {
    /// Claims the active-setup event for `install_dir`. Returns `None` when another setup already holds it,
    /// after signalling that setup's `show` event so its progress window comes to the front.
    pub fn try_claim(install_dir: &Path, on_wake: impl Fn() + Send + 'static) -> Option<Self> {
        let canonical = crate::paths::canonical_lenient(install_dir);
        let (active_name, show_name) = dc_release::setup_event_names(&canonical);
        Self::try_claim_named(&active_name, &show_name, on_wake)
    }

    fn try_claim_named(
        active_name: &str,
        show_name: &str,
        on_wake: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{
            CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects,
        };
        use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
        use windows::core::HSTRING;

        let active_h = unsafe { CreateEventW(None, true, false, &HSTRING::from(active_name)) }.ok()?;
        let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let active = OwnedEvent(active_h);
        let show_h = unsafe { CreateEventW(None, false, false, &HSTRING::from(show_name)) }.ok()?;
        let show = OwnedEvent(show_h);
        if existed {
            unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = SetEvent(show.0);
            }
            return None;
        }
        let stop_h = unsafe { CreateEventW(None, true, false, None) }.ok()?;
        let stop = std::sync::Arc::new(OwnedEvent(stop_h));
        let cancel = stop.clone();
        let worker = std::thread::Builder::new()
            .name("setup-wake".into())
            .spawn(move || {
                let handles = [cancel.raw(), show.raw()];
                loop {
                    let result = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
                    if result.0 != WAIT_OBJECT_0.0 + 1 {
                        break;
                    }
                    on_wake();
                }
            })
            .ok();
        Some(Self {
            stop,
            _active: active,
            worker,
        })
    }
}

impl Drop for SetupLock {
    fn drop(&mut self) {
        use windows::Win32::System::Threading::SetEvent;
        unsafe {
            let _ = SetEvent(self.stop.0);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uninstall_entries_must_name_the_publisher_and_the_same_install() {
        let dir = Path::new(r"C:\Users\x\AppData\Local\Programs\rustycord");
        let location = dir.to_str().unwrap();
        let command = format!("\"{}\"", dir.join(crate::paths::UNINSTALLER).display());
        assert!(uninstall_entry_matches(PUBLISHER, location, &command, dir));
        assert!(!uninstall_entry_matches(
            "another publisher",
            location,
            &command,
            dir
        ));
        assert!(!uninstall_entry_matches(
            PUBLISHER,
            r"D:\other\rustycord",
            &command,
            dir
        ));
        assert!(!uninstall_entry_matches(
            PUBLISHER,
            location,
            &format!("{command} --other"),
            dir
        ));
    }

    #[test]
    fn credential_cleanup_accepts_only_the_default_profile_namespaces() {
        for target in [
            "rustycord/session",
            "rustycord/account-1",
            "rustycord-plugins/file-upload-key",
        ] {
            assert!(default_credential_target(target), "{target}");
        }
        for target in [
            "rustycord-secondary/session",
            "rustycord-plugins-secondary/file-upload-key",
            "other/session",
            "rustycord/",
        ] {
            assert!(!default_credential_target(target), "{target}");
        }
    }

    #[test]
    fn setup_lock_excludes_second_claim_and_wakes_owner() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let active = format!("Local\\rustycord-test-setup-{}-{suffix}.active", std::process::id());
        let show = format!("Local\\rustycord-test-setup-{}-{suffix}.show", std::process::id());
        let wakes = std::sync::Arc::new(AtomicUsize::new(0));
        let wakes_cb = wakes.clone();
        let first = SetupLock::try_claim_named(&active, &show, move || {
            wakes_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("first claim succeeds");
        assert!(SetupLock::try_claim_named(&active, &show, || {}).is_none());
        let deadline = Instant::now() + Duration::from_secs(2);
        while wakes.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        drop(first);
        assert!(SetupLock::try_claim_named(&active, &show, || {}).is_some());
    }

    #[test]
    fn a_startup_command_is_matched_to_its_install_folder() {
        let dir = Path::new(r"C:\Users\x\AppData\Local\Programs\rustycord");
        assert!(startup_command_is_in(
            r#""C:\Users\x\AppData\Local\Programs\rustycord\rustycord.exe" --start-inactive"#,
            dir
        ));
        assert!(startup_command_is_in(
            r#""c:\users\x\appdata\local\programs\RUSTYCORD\rustycord.exe" --start-inactive --start-minimized"#,
            dir
        ));
        assert!(!startup_command_is_in(
            r#""D:\other\rustycord.exe" --start-inactive"#,
            dir
        ));
        assert!(!startup_command_is_in(
            r#""C:\Users\x\AppData\Local\Programs\rustycord\other.exe" --start-inactive"#,
            dir
        ));
        assert!(!startup_command_is_in("", dir));

        let reg = discord_protocol_values(&dir.join("rustycord.exe"));
        assert_eq!(reg.len(), 4);
        assert_eq!(reg[0].2, "URL:discord Protocol");
        assert_eq!(reg[1].1, Some("URL Protocol"));
        assert_eq!(
            reg[2].2,
            r#""C:\Users\x\AppData\Local\Programs\rustycord\rustycord.exe",-1"#
        );
        assert_eq!(
            reg[3].2,
            r#""C:\Users\x\AppData\Local\Programs\rustycord\rustycord.exe" --url -- "%1""#
        );
        assert!(startup_command_is_in(&reg[3].2, dir));
    }
    #[test]
    fn shortcut_carries_the_toast_application_identity() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let scratch = std::env::temp_dir().join(format!(
            "rustycord-shortcut-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir(&scratch).unwrap();
        let link = scratch.join("test.lnk");
        let exe = std::env::current_exe().unwrap();
        create_shortcut(&link, &exe, &scratch).unwrap();
        assert!(shortcut_owned_by(&link, &exe).unwrap());
        assert!(!shortcut_owned_by(&link, &scratch.join("another.exe")).unwrap());
        unsafe {
            let shell: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            let file: IPersistFile = windows::core::Interface::cast(&shell).unwrap();
            file.Load(
                PCWSTR(wide(&link).as_ptr()),
                windows::Win32::System::Com::STGM_READ,
            )
            .unwrap();
            let properties: windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore =
                windows::core::Interface::cast(&shell).unwrap();
            let value = properties
                .GetValue(&windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID)
                .unwrap();
            assert_eq!(value.vt(), windows::Win32::System::Variant::VT_LPWSTR);
            assert_eq!(
                windows::core::BSTR::try_from(&value).unwrap().to_string(),
                crate::app_id::APP_ID
            );
        }
        std::fs::remove_file(link).unwrap();
        std::fs::remove_dir(scratch).unwrap();
    }

    #[test]
    fn the_shortcut_and_the_app_share_one_identity_constant() {
        assert_eq!(crate::app_id::APP_ID, "rustycord.desktop");
    }

    #[test]
    fn the_self_delete_helper_never_interpolates_paths() {
        for name in [
            "RUSTYCORD_WAIT_PID",
            "RUSTYCORD_REMOVE_EXE",
            "RUSTYCORD_REMOVE_DIR",
        ] {
            assert!(SELF_DELETE_SCRIPT.contains(&format!("$env:{name}")));
        }
        assert!(SELF_DELETE_SCRIPT.contains("Wait-Process -Id"));
        assert!(!SELF_DELETE_SCRIPT.contains("C:\\"));
    }

    #[test]
    fn image_paths_are_matched_by_place_and_unreadable_ones_only_by_name() {
        let me = std::env::current_exe().unwrap();
        let upper = PathBuf::from(me.to_string_lossy().to_uppercase());
        let slashes = PathBuf::from(me.to_string_lossy().replace('\\', "/"));
        let verbatim = PathBuf::from(format!(r"\\?\{}", me.display()));
        for image in [&upper, &slashes, &verbatim] {
            assert_eq!(classify(Some(image), "x.exe", &me), Match::Yes);
        }
        assert_eq!(
            classify(Some(Path::new(r"C:\elsewhere\x.exe")), "x.exe", &me),
            Match::No
        );
        assert_eq!(classify(None, "RustyCord.EXE", &me), Match::Unknown);
        assert_eq!(classify(None, "other.exe", &me), Match::No);
        // This very process is found through the real process list, whatever the spelling asked for.
        for spelling in [&me, &upper, &slashes] {
            assert!(
                running(spelling)
                    .iter()
                    .any(|process| process.pid == std::process::id() && process.known),
                "{}",
                spelling.display()
            );
        }
    }

    #[test]
    fn should_close_window_skips_platform_dispatcher_and_keeps_tray_windows() {
        assert!(!should_close_window("Zed::PlatformWindow", false));
        assert!(!should_close_window("Zed::PlatformWindow", true));
        assert!(should_close_window("Zed::Window", true));
        assert!(should_close_window("Zed::Window", false));
        assert!(!should_close_window("OleMainThreadWndClass", false));
        assert!(should_close_window("SomeDialogClass", true));
    }
}
