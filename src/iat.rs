//! Replaces Windows functions through import address tables (IAT).
//!
//! Only modules from the game folder are patched. Direct3D, the video driver and overlays keep
//! calling the real functions: `Present`, for one, must see the real size of the window.
//!
//! There is also one change in the export table of `d3d9.dll`, see `replace_export`.

use crate::winmm;
use std::collections::BTreeSet;
use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_void;
use std::path::Path;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::Once;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::Storage::FileSystem::GetLongPathNameW;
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
use windows_sys::Win32::System::SystemServices::IMAGE_DOS_SIGNATURE;
use windows_sys::Win32::System::SystemServices::IMAGE_EXPORT_DIRECTORY;
use windows_sys::Win32::System::SystemServices::IMAGE_IMPORT_DESCRIPTOR;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// What gets replaced with what. Names are NUL-terminated, as `GetProcAddress` expects.
#[derive(Clone, Copy)]
pub struct Hook {
    pub dll: &'static CStr,
    pub name: &'static CStr,
    /// The addresses of the real function and of ours
    pub original: usize,
    pub replacement: usize,
}

impl Hook {
    /// For the function that everybody finds under this name now
    pub fn new(dll: &'static CStr, name: &'static CStr, replacement: *const ()) -> Self {
        let original = unsafe {
            let module = GetModuleHandleA(dll.as_ptr() as *const u8);
            GetProcAddress(module, name.as_ptr() as *const u8).map_or(0, |f| f as usize)
        };
        Self {
            dll,
            name,
            original,
            replacement: replacement as usize,
        }
    }
}

struct Setup {
    game_dir: PathBuf,
    hooks: Vec<Hook>,
}

static SETUP: OnceLock<Setup> = OnceLock::new();

pub fn init(game_dir: &Path, hooks: Vec<Hook>) {
    let _ = SETUP.set(Setup {
        game_dir: game_dir.to_path_buf(),
        hooks,
    });
    patch_game_modules();
}

/// The names of the functions that a module exports, and their places in its table. The table
/// contains distances from the start of the module.
pub unsafe fn exports(base: *mut u8) -> impl Iterator<Item = (&'static CStr, *mut usize)> {
    let at = move |address: u32| base.add(address as usize);
    let address = directory(base, IMAGE_DIRECTORY_ENTRY_EXPORT).VirtualAddress;
    let table = (address != 0).then(|| *(at(address) as *const IMAGE_EXPORT_DIRECTORY));
    let table = table.unwrap_or_default();
    (0..table.NumberOfNames as usize).map(move |i| {
        let name = *(at(table.AddressOfNames) as *const u32).add(i);
        let number = *(at(table.AddressOfNameOrdinals) as *const u16).add(i);
        let functions = at(table.AddressOfFunctions) as *mut usize;
        let name = CStr::from_ptr(at(name) as *const c_char);
        (name, functions.add(number as usize))
    })
}

/// Address of a function that a module exports, or zero.
///
/// `GetProcAddress` would find the same, but the compatibility layer of Windows may change its
/// answer to a function of the layer.
pub unsafe fn exported(base: *mut u8, name: &CStr) -> usize {
    let Some((_, place)) = exports(base).find(|export| export.0 == name) else {
        return 0;
    };
    let table = directory(base, IMAGE_DIRECTORY_ENTRY_EXPORT);
    let table = table.VirtualAddress as usize..(table.VirtualAddress + table.Size) as usize;
    if table.contains(&*place) {
        // The text there says which function of which other library to take
        return GetProcAddress(base.cast(), name.as_ptr().cast()).map_or(0, |f| f as usize);
    }
    // An overlay may have put its own function there, on either side of the module
    (base as usize).wrapping_add(*place)
}

/// Gives another address to a function that a module exports, for those who look for it from now on.
/// Returns the one that the others have found before, unless something goes wrong.
pub unsafe fn replace_export(base: *mut u8, name: &CStr, function: usize) -> Option<usize> {
    let before = exported(base, name);
    let (_, place) = exports(base).find(|export| export.0 == name)?;
    write_pointer(place, function.wrapping_sub(base as usize)).then_some(before)
}

/// The headers of a loaded module. A program with a copy protection may have wiped them.
unsafe fn headers<'a>(base: *const u8) -> Option<&'a IMAGE_NT_HEADERS32> {
    let dos = (base as *const IMAGE_DOS_HEADER).as_ref()?;
    let nt = base.offset(dos.e_lfanew as isize) as *const IMAGE_NT_HEADERS32;
    (dos.e_magic == IMAGE_DOS_SIGNATURE).then(|| &*nt)
}

/// Where a table of a loaded module is
unsafe fn directory(base: *const u8, index: u16) -> IMAGE_DATA_DIRECTORY {
    let nt = headers(base);
    nt.map_or_else(Default::default, |nt| {
        nt.OptionalHeader.DataDirectory[index as usize]
    })
}

/// Replacement for a function that the game looked up with `GetProcAddress`
pub fn replacement_for(address: usize) -> Option<usize> {
    // There may be a game that looks for a function whenever it needs it
    static LOGGED: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());
    let hooks = &SETUP.get()?.hooks;
    let hook = hooks.iter().find(|hook| hook.original == address)?;
    if LOGGED.lock().unwrap().insert(address) {
        crate::log!("GetProcAddress: {}", hook.name.to_string_lossy());
    }
    Some(hook.replacement)
}

/// Does something with a module while it cannot be unloaded, unless it is gone already. Another
/// thread of the game may be about to do that.
pub fn hold<R>(module: HMODULE, run: impl FnOnce() -> R) -> Option<R> {
    let (flags, mut held) = (GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, null_mut());
    if unsafe { GetModuleHandleExW(flags, module as *const u16, &mut held) } == 0 {
        return None;
    }
    let result = run();
    unsafe { FreeLibrary(held) };
    Some(result)
}

/// Everything that is loaded into the process
pub fn modules() -> impl Iterator<Item = HMODULE> {
    let mut modules: [HMODULE; 512] = [null_mut(); 512];
    let (mut bytes, size) = (0, size_of_val(&modules) as u32);
    // It may fail if another thread loads or unloads something in the middle of it
    for _ in 0..10 {
        let (process, list) = (unsafe { GetCurrentProcess() }, modules.as_mut_ptr());
        if unsafe { K32EnumProcessModules(process, list, size, &mut bytes) } != 0 {
            break;
        }
    }
    modules
        .into_iter()
        .take(bytes as usize / size_of::<HMODULE>())
}

/// Libraries that are not a part of the game even if they are in its folder. They stand for those of
/// Windows: a wrapper, or a second copy of this DLL. It must not get its own functions instead of the
/// real ones.
const NOT_OF_THE_GAME: [&str; 2] = ["d3d9.dll", winmm::NAME];

/// Walks through all loaded game modules. Safe to call repeatedly: patched entries are skipped.
pub fn patch_game_modules() {
    let Some(setup) = SETUP.get() else { return };
    for module in modules() {
        let name = module_name(module).to_lowercase();
        if NOT_OF_THE_GAME.contains(&&*name) || !is_inside(&module_path(module), &setup.game_dir) {
            continue;
        }
        let patched = hold(module, || unsafe {
            patch_module(module as *mut u8, &setup.hooks)
        });
        if let Some(patched) = patched.filter(|names| !names.is_empty()) {
            crate::log!("patched {}: {}", module_name(module), patched.join(", "));
        }
    }
}

/// The parts of the compatibility layer of Windows that are in the process, if this game has any
/// fixes
pub fn compatibility_fixes() -> Vec<String> {
    const LIBRARIES: [&str; 6] = [
        "acgenral.dll",
        "aclayers.dll",
        "acredir.dll",
        "acspecfc.dll",
        "acwinrt.dll",
        "acxtrnal.dll",
    ];
    modules()
        .map(module_name)
        .filter(|name| LIBRARIES.contains(&&*name.to_lowercase()))
        .collect()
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
    module_of(at).map_or_else(|| "unknown code".to_string(), module_name)
}

/// The module that has something at this address
unsafe fn module_of(address: usize) -> Option<HMODULE> {
    let mut module = null_mut();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let is_found = GetModuleHandleExW(flags, address as *const u16, &mut module) != 0;
    is_found.then_some(module)
}

pub fn module_path(module: HMODULE) -> PathBuf {
    let mut buf = [0u16; 1024];
    let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    usual_path(&String::from_utf16_lossy(&buf[..len]))
}

/// The same path as Windows shows it to people. Launchers may start a game by way of `\\?\C:\Games`, and
/// old installers write paths like `C:\PROGRA~1\GAME~1` into shortcuts and into the registry. Such a
/// path does not look like that of the folder of the game, although it may be the same.
pub fn usual_path(path: &str) -> PathBuf {
    let is_drive = |path: &&str| path.as_bytes().get(1) == Some(&b':');
    let path = path.strip_prefix(r"\\?\").filter(is_drive).unwrap_or(path);
    let as_it_is = PathBuf::from(path);
    if !path.contains('~') {
        return as_it_is;
    }
    let short = path.encode_utf16().chain([0]).collect::<Vec<_>>();
    let mut buf = [0u16; 1024];
    let size = buf.len() as u32;
    let len = unsafe { GetLongPathNameW(short.as_ptr(), buf.as_mut_ptr(), size) };
    if len == 0 || len > size {
        return as_it_is;
    }
    PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]))
}

pub fn module_name(module: HMODULE) -> String {
    let path = module_path(module);
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

pub fn is_inside(path: &Path, dir: &Path) -> bool {
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    lower(path).starts_with(lower(dir))
}

/// Rewrites the import table of one loaded module. Returns the names of the replaced functions.
pub unsafe fn patch_module(base: *mut u8, hooks: &[Hook]) -> Vec<String> {
    let mut patched = Vec::new();
    let table = directory(base, IMAGE_DIRECTORY_ENTRY_IMPORT).VirtualAddress as usize;
    let Some(nt) = headers(base).filter(|_| table != 0) else {
        return patched;
    };
    // Some linkers and packers leave nothing in the place of the names, or something that has no meaning.
    // Windows does not look at what is outside of the module, either. An import by number is a value
    // that is too large for a place in there.
    let inside = nt.OptionalHeader.SizeOfHeaders as usize..nt.OptionalHeader.SizeOfImage as usize;

    let mut desc = base.add(table) as *const IMAGE_IMPORT_DESCRIPTOR;
    while (*desc).Name != 0 && (*desc).FirstThunk != 0 {
        let dll = CStr::from_ptr(base.add((*desc).Name as usize) as *const c_char);
        let names = Some((*desc).Anonymous.OriginalFirstThunk as usize);
        let names = names.filter(|names| inside.contains(names));
        let slots = base.add((*desc).FirstThunk as usize) as *mut usize;

        let mut i = 0;
        while *slots.add(i) != 0 {
            let slot = slots.add(i);
            let name = names
                .map(|names| *(base.add(names) as *const usize).add(i))
                .filter(|entry| inside.contains(entry))
                .map(|entry| CStr::from_ptr(base.add(entry + 2) as *const c_char));

            for hook in hooks.iter().filter(|hook| same_name(hook.dll, dll)) {
                let found = match name {
                    Some(name) => name == hook.name,
                    None if *slot == hook.original => true,
                    None => {
                        hook.name == c"Direct3DCreate9" && place_of_the_layer(slots) == Some(slot)
                    }
                };
                if found && *slot != hook.replacement && write_pointer(slot, hook.replacement) {
                    patched.push(hook.name.to_string_lossy().into_owned());
                }
            }
            i += 1;
        }
        desc = desc.add(1);
    }
    patched
}

/// The only place in an import table where the compatibility layer of Windows has put a function of its
/// own, if there is exactly one. The layer is there when Windows starts a program for the first time, and
/// in the compatibility modes.
///
/// In a table without names nobody could tell what such a function stands for, because its address is a
/// secret of the layer. But it replaces no more than two functions of Direct3D 9, and an old game does
/// not know the second one, `Direct3DCreate9Ex`.
unsafe fn place_of_the_layer(slots: *mut usize) -> Option<*mut usize> {
    let is_of_the_layer = |slot: &*mut usize| {
        let module = module_of(**slot).map(module_name);
        module.is_some_and(|name| name.eq_ignore_ascii_case("apphelp.dll"))
    };
    let slots = (0..).map(|i| slots.add(i));
    let mut found = slots.take_while(|slot| **slot != 0).filter(is_of_the_layer);
    let first = found.next();
    first.filter(|_| found.next().is_none())
}

fn same_name(a: &CStr, b: &CStr) -> bool {
    a.to_bytes().eq_ignore_ascii_case(b.to_bytes())
}

/// Writes a pointer to read-only memory, such as an import table. Returns whether that has worked: a copy
/// protection may forbid it, for example.
pub unsafe fn write_pointer(slot: *mut usize, value: usize) -> bool {
    // The protection is for a whole page. Two threads that write there at the same time could take it
    // away from each other.
    static WRITING: Mutex<()> = Mutex::new(());
    let _turn = WRITING.lock().unwrap();
    let (page, size) = (slot as *const c_void, size_of::<usize>());
    let mut old = 0;
    if VirtualProtect(page, size, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
        static LOGGED: Once = Once::new();
        let error = GetLastError();
        LOGGED.call_once(|| crate::log!("some functions cannot be replaced: error {error}"));
        return false;
    }
    *slot = value;
    VirtualProtect(page, size, old, &mut old);
    true
}
