//! Replaces Windows functions through import address tables (IAT).
//!
//! Only modules from the game folder are patched. Direct3D, the video driver and overlays keep
//! calling the real functions: `Present`, for one, must see the real size of the window.
//!
//! There is also one change in the export table of this DLL, see `replace_export`.

use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_void;
use std::path::Path;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::Diagnostics::Debug::IMAGE_DATA_DIRECTORY;
use windows_sys::Win32::System::Diagnostics::Debug::IMAGE_DIRECTORY_ENTRY_EXPORT;
use windows_sys::Win32::System::Diagnostics::Debug::IMAGE_DIRECTORY_ENTRY_IMPORT;
use windows_sys::Win32::System::Diagnostics::Debug::IMAGE_NT_HEADERS32;
use windows_sys::Win32::System::LibraryLoader::GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS;
use windows_sys::Win32::System::LibraryLoader::GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleA;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleExW;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
use windows_sys::Win32::System::Memory::PAGE_EXECUTE_READWRITE;
use windows_sys::Win32::System::Memory::VirtualProtect;
use windows_sys::Win32::System::ProcessStatus::K32EnumProcessModules;
use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows_sys::Win32::System::SystemServices::IMAGE_DOS_HEADER;
use windows_sys::Win32::System::SystemServices::IMAGE_EXPORT_DIRECTORY;
use windows_sys::Win32::System::SystemServices::IMAGE_IMPORT_DESCRIPTOR;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// What gets replaced with what. Names are NUL-terminated, as `GetProcAddress` expects.
pub struct Hook {
    pub dll: &'static CStr,
    pub name: &'static CStr,
    pub replacement: usize,
}

impl Hook {
    /// Address of the real function
    pub fn original(&self) -> usize {
        unsafe {
            let module = GetModuleHandleA(self.dll.as_ptr() as *const u8);
            GetProcAddress(module, self.name.as_ptr() as *const u8).map_or(0, |f| f as usize)
        }
    }
}

struct Setup {
    own_module: usize,
    game_dir: PathBuf,
    /// Replacements paired with the addresses of the real functions
    hooks: Vec<(Hook, usize)>,
}

static SETUP: OnceLock<Setup> = OnceLock::new();

pub fn init(own_module: HMODULE, game_dir: &Path, hooks: Vec<Hook>) {
    let hooks = hooks
        .into_iter()
        .map(|hook| {
            let original = hook.original();
            (hook, original)
        })
        .collect();
    let _ = SETUP.set(Setup {
        own_module: own_module as usize,
        game_dir: game_dir.to_path_buf(),
        hooks,
    });
    patch_game_modules();
}

/// Gives another address to a function that a module exports, for those who look for it from now on.
/// Returns whether there is such a function.
pub unsafe fn replace_export(base: *mut u8, name: &CStr, function: usize) -> bool {
    let at = |address: u32| base.add(address as usize);
    let directory = directory(base, IMAGE_DIRECTORY_ENTRY_EXPORT);
    if directory.VirtualAddress == 0 {
        return false;
    }
    let exports = &*(at(directory.VirtualAddress) as *const IMAGE_EXPORT_DIRECTORY);
    let names = at(exports.AddressOfNames) as *const u32;
    let same = |i: &usize| CStr::from_ptr(at(*names.add(*i)) as *const c_char) == name;
    let Some(found) = (0..exports.NumberOfNames as usize).find(same) else {
        return false;
    };
    let number = *(at(exports.AddressOfNameOrdinals) as *const u16).add(found);
    let functions = at(exports.AddressOfFunctions) as *mut usize;
    // The table contains distances from the start of the module
    write_pointer(functions.add(number as usize), function - base as usize);
    true
}

/// Where a table of a loaded module is
unsafe fn directory(base: *mut u8, index: u16) -> IMAGE_DATA_DIRECTORY {
    let dos = &*(base as *const IMAGE_DOS_HEADER);
    let nt = &*(base.offset(dos.e_lfanew as isize) as *const IMAGE_NT_HEADERS32);
    nt.OptionalHeader.DataDirectory[index as usize]
}

/// Replacement for a function that the game looked up with `GetProcAddress`
pub fn replacement_for(address: usize) -> Option<usize> {
    let hooks = &SETUP.get()?.hooks;
    let (hook, _) = hooks.iter().find(|(_, original)| *original == address)?;
    crate::log!("GetProcAddress: {}", hook.name.to_string_lossy());
    Some(hook.replacement)
}

/// Everything that is loaded into the process
fn modules() -> impl Iterator<Item = HMODULE> {
    let mut modules: [HMODULE; 512] = [null_mut(); 512];
    let mut bytes = 0;
    unsafe {
        K32EnumProcessModules(
            GetCurrentProcess(),
            modules.as_mut_ptr(),
            size_of_val(&modules) as u32,
            &mut bytes,
        )
    };
    modules
        .into_iter()
        .take(bytes as usize / size_of::<HMODULE>())
}

/// Walks through all loaded game modules. Safe to call repeatedly: patched entries are skipped.
pub fn patch_game_modules() {
    let Some(setup) = SETUP.get() else { return };
    for module in modules() {
        if module as usize == setup.own_module {
            continue;
        }
        let path = module_path(module);
        if !is_inside(&path, &setup.game_dir) {
            continue;
        }
        let patched = unsafe { patch_module(module as *mut u8, &setup.hooks) };
        if !patched.is_empty() {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            crate::log!("patched {file}: {}", patched.join(", "));
        }
    }
}

/// The names of the modules that belong neither to the game nor to Windows, such as overlays
pub fn foreign_modules(game_dir: &Path) -> Vec<String> {
    let mut buf = [0u16; 512];
    let len = unsafe { GetSystemWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let windows = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
    modules()
        .map(module_path)
        .filter(|path| !is_inside(path, game_dir) && !is_inside(path, &windows))
        .filter_map(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
        .collect()
}

/// Writes them down whenever there are others than before. They are the first to look at when a game
/// misbehaves.
pub fn log_foreign_modules() {
    static KNOWN: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let Some(setup) = SETUP.get() else { return };
    let (now, mut known) = (foreign_modules(&setup.game_dir), KNOWN.lock().unwrap());
    if *known != now {
        crate::log!("also in the process: {}", now.join(", "));
        *known = now;
    }
}

/// The module whose code runs first when somebody calls this function. Overlays put a jump at the
/// beginning of a function, sometimes by way of some memory that does not belong to any module.
pub unsafe fn runs_in(function: usize) -> String {
    let mut at = function;
    // Nobody jumps that many times, except in a circle
    for _ in 0..8 {
        let code = *(at as *const [u8; 6]);
        at = match code {
            [0xe9, a, b, c, d, _] => (at + 5).wrapping_add(usize::from_le_bytes([a, b, c, d])),
            [0xeb, distance, ..] => (at + 2).wrapping_add_signed(distance as i8 as isize),
            [0xff, 0x25, a, b, c, d] => *(usize::from_le_bytes([a, b, c, d]) as *const usize),
            _ => break,
        };
    }
    let mut module = null_mut();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    if GetModuleHandleExW(flags, at as *const u16, &mut module) == 0 {
        return "unknown code".to_string();
    }
    let path = module_path(module);
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub fn module_path(module: HMODULE) -> PathBuf {
    let mut buf = [0u16; 1024];
    let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    PathBuf::from(String::from_utf16_lossy(&buf[..len]))
}

pub fn is_inside(path: &Path, dir: &Path) -> bool {
    let lower = |p: &Path| p.to_string_lossy().to_lowercase();
    lower(path).starts_with(&(lower(dir) + "\\"))
}

/// Rewrites the import table of one loaded module. Returns the names of the replaced functions.
pub unsafe fn patch_module(base: *mut u8, hooks: &[(Hook, usize)]) -> Vec<String> {
    let mut patched = Vec::new();
    let directory = directory(base, IMAGE_DIRECTORY_ENTRY_IMPORT);
    if directory.VirtualAddress == 0 {
        return patched;
    }

    let mut desc = base.add(directory.VirtualAddress as usize) as *const IMAGE_IMPORT_DESCRIPTOR;
    while (*desc).Name != 0 {
        let dll = CStr::from_ptr(base.add((*desc).Name as usize) as *const c_char);
        let names_rva = (*desc).Anonymous.OriginalFirstThunk as usize;
        let slots = base.add((*desc).FirstThunk as usize) as *mut usize;

        let mut i = 0;
        while *slots.add(i) != 0 {
            let slot = slots.add(i);
            // The name is there only if the linker kept the name table and the import is not by
            // ordinal
            let name = (names_rva != 0)
                .then(|| *(base.add(names_rva) as *const usize).add(i))
                .filter(|entry| entry & 0x8000_0000 == 0)
                .map(|entry| CStr::from_ptr(base.add(entry + 2) as *const c_char));

            for (hook, original) in hooks.iter().filter(|(hook, _)| same_name(hook.dll, dll)) {
                let found = match name {
                    Some(name) => name == hook.name,
                    None => slot.read() == *original,
                };
                if found && *slot != hook.replacement {
                    write_pointer(slot, hook.replacement);
                    patched.push(hook.name.to_string_lossy().into_owned());
                }
            }
            i += 1;
        }
        desc = desc.add(1);
    }
    patched
}

fn same_name(a: &CStr, b: &CStr) -> bool {
    a.to_bytes().eq_ignore_ascii_case(b.to_bytes())
}

/// Writes a pointer to read-only memory, such as an import table
unsafe fn write_pointer(slot: *mut usize, value: usize) {
    let (page, size) = (slot as *const c_void, size_of::<usize>());
    let mut old = 0;
    VirtualProtect(page, size, PAGE_EXECUTE_READWRITE, &mut old);
    *slot = value;
    VirtualProtect(page, size, old, &mut old);
}
