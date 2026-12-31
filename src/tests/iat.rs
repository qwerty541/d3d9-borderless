//! Changes in the import and export tables, on a module put together by hand.

use crate::iat::Hook;
use crate::iat::exported;
use crate::iat::foreign_modules;
use crate::iat::hold;
use crate::iat::is_inside;
use crate::iat::module_name;
use crate::iat::module_path;
use crate::iat::modules;
use crate::iat::patch_module;
use crate::iat::replace_export;
use crate::iat::runs_in;
use crate::iat::usual_path;
use crate::iat::write_pointer;
use std::env;
use std::ffi::CStr;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::ptr::null;
use std::ptr::null_mut;
use std::thread;
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
use windows_sys::Win32::System::Diagnostics::Debug::IMAGE_DIRECTORY_ENTRY_EXPORT;
use windows_sys::Win32::System::Diagnostics::Debug::IMAGE_DIRECTORY_ENTRY_IMPORT;
use windows_sys::Win32::System::Diagnostics::Debug::IMAGE_NT_HEADERS32;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
use windows_sys::Win32::System::Memory::MEM_COMMIT;
use windows_sys::Win32::System::Memory::MEM_RESERVE;
use windows_sys::Win32::System::Memory::PAGE_READONLY;
use windows_sys::Win32::System::Memory::VirtualAlloc;
use windows_sys::Win32::System::SystemServices::IMAGE_DOS_HEADER;
use windows_sys::Win32::System::SystemServices::IMAGE_DOS_SIGNATURE;
use windows_sys::Win32::System::SystemServices::IMAGE_EXPORT_DIRECTORY;
use windows_sys::Win32::System::SystemServices::IMAGE_IMPORT_DESCRIPTOR;
use windows_sys::s;
use windows_sys::w;

#[derive(Clone, Copy)]
enum Import {
    Name(&'static str),
    Ordinal(u32),
}

use Import::Name;
use Import::Ordinal;

/// A module as the loader leaves it in memory: the headers, the import table and what it refers to
struct Image {
    /// Not bytes, because the tables need alignment
    memory: Vec<u32>,
    used: usize,
}

impl Image {
    fn new() -> Self {
        let mut image = Self {
            memory: vec![0; 2048],
            used: 1024,
        };
        unsafe {
            let dos = &mut *(image.base() as *mut IMAGE_DOS_HEADER);
            (dos.e_magic, dos.e_lfanew) = (IMAGE_DOS_SIGNATURE, 0x40);
            let header = &mut (*image.headers()).OptionalHeader;
            (header.SizeOfHeaders, header.SizeOfImage) = (1024, 8192);
        }
        image
    }

    fn headers(&mut self) -> *mut IMAGE_NT_HEADERS32 {
        unsafe { self.base().add(0x40) as *mut IMAGE_NT_HEADERS32 }
    }

    fn base(&mut self) -> *mut u8 {
        self.memory.as_mut_ptr() as *mut u8
    }

    /// Puts data into the module and returns its address relative to the start of the module
    fn put<T: Copy>(&mut self, data: &[T]) -> u32 {
        let at = self.used;
        self.used = (at + size_of_val(data)).next_multiple_of(4);
        unsafe {
            let target = self.base().add(at) as *mut T;
            target.copy_from_nonoverlapping(data.as_ptr(), data.len());
        }
        at as u32
    }

    /// The name table entry of one import
    fn name_entry(&mut self, import: Import) -> u32 {
        match import {
            Ordinal(number) => 0x8000_0000 | number,
            Name(name) => {
                // Two bytes of a hint come before the name
                let entry = [&[0, 0], name.as_bytes(), &[0]].concat();
                self.put(&entry)
            }
        }
    }

    /// Fills the import table: the DLL, what is imported from it and the addresses that the loader
    /// has found. Returns the places of the addresses.
    fn import(&mut self, dlls: &[(&str, &[(Import, usize)])], keep_names: bool) -> Vec<u32> {
        let mut descriptors = Vec::new();
        let mut addresses = Vec::new();
        for (dll, imports) in dlls {
            let mut names = imports
                .iter()
                .map(|i| self.name_entry(i.0))
                .collect::<Vec<_>>();
            names.push(0);
            let mut slots = imports.iter().map(|i| i.1).collect::<Vec<_>>();
            slots.push(0);
            let mut descriptor = IMAGE_IMPORT_DESCRIPTOR::default();
            if keep_names {
                descriptor.Anonymous.OriginalFirstThunk = self.put(&names);
            }
            descriptor.FirstThunk = self.put(&slots);
            descriptor.Name = self.put(&[dll.as_bytes(), &[0]].concat());
            addresses.extend((0..imports.len() as u32).map(|i| descriptor.FirstThunk + i * 4));
            descriptors.push(descriptor);
        }
        descriptors.push(IMAGE_IMPORT_DESCRIPTOR::default());
        let table = self.put(&descriptors);
        self.set_directory(IMAGE_DIRECTORY_ENTRY_IMPORT, table);
        addresses
    }

    /// Fills the export table. Every function has a distance from the start of the module, and some
    /// have a name. Returns the places of the distances.
    fn export(&mut self, functions: &[u32], names: &[(&CStr, u16)]) -> Vec<u32> {
        let numbers = names.iter().map(|name| name.1).collect::<Vec<_>>();
        let names = names
            .iter()
            .map(|name| self.put(name.0.to_bytes_with_nul()))
            .collect::<Vec<_>>();
        let directory = IMAGE_EXPORT_DIRECTORY {
            NumberOfFunctions: functions.len() as u32,
            NumberOfNames: names.len() as u32,
            AddressOfFunctions: self.put(functions),
            AddressOfNames: self.put(&names),
            AddressOfNameOrdinals: self.put(&numbers),
            ..Default::default()
        };
        let table = self.put(&[directory]);
        self.set_directory(IMAGE_DIRECTORY_ENTRY_EXPORT, table);
        (0..functions.len() as u32)
            .map(|i| directory.AddressOfFunctions + i * 4)
            .collect()
    }

    fn set_directory(&mut self, index: u16, address: u32) {
        let header = unsafe { &mut (*self.headers()).OptionalHeader };
        header.DataDirectory[index as usize].VirtualAddress = address;
    }

    fn import_table(&mut self) -> *mut IMAGE_IMPORT_DESCRIPTOR {
        let header = unsafe { &(*self.headers()).OptionalHeader };
        let table = header.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT as usize].VirtualAddress;
        unsafe { self.base().add(table as usize) as *mut IMAGE_IMPORT_DESCRIPTOR }
    }

    fn values(&self, addresses: &[u32]) -> Vec<u32> {
        addresses
            .iter()
            .map(|a| self.memory[*a as usize / 4])
            .collect()
    }

    fn patch(&mut self) -> Vec<String> {
        unsafe { patch_module(self.base(), &hooks()) }
    }
}

fn hooks() -> [Hook; 4] {
    let hook = |dll, name, original, replacement| Hook {
        dll,
        name,
        original,
        replacement,
    };
    [
        hook(c"user32.dll", c"GetCursorPos", 0x11, 0xA1),
        hook(c"user32.dll", c"ClipCursor", 0x12, 0xA2),
        // Some know this one by another address
        hook(c"user32.dll", c"ClipCursor", 0x22, 0xA2),
        hook(c"kernel32.dll", c"LoadLibraryA", 0x13, 0xA3),
    ]
}

#[test]
fn imports_are_replaced_by_name() {
    let mut image = Image::new();
    let slots = image.import(
        &[
            // The case of the name is up to the linker
            (
                "USER32.dll",
                &[(Name("GetCursorPos"), 0x11), (Name("GetDC"), 0x77)],
            ),
            // Somebody else has replaced this one already
            ("KERNEL32.dll", &[(Name("LoadLibraryA"), 0x99)]),
        ],
        true,
    );
    assert_eq!(image.patch(), ["GetCursorPos", "LoadLibraryA"]);
    assert_eq!(image.values(&slots), [0xA1, 0x77, 0xA3]);
}

/// Another module may export a function with the same name
#[test]
fn same_name_from_another_library_is_left_alone() {
    let mut image = Image::new();
    let slots = image.import(&[("game.dll", &[(Name("GetCursorPos"), 0x11)])], true);
    assert!(image.patch().is_empty());
    assert_eq!(image.values(&slots), [0x11]);
}

#[test]
fn imports_without_a_name_are_replaced_by_address() {
    let mut image = Image::new();
    let imports = [(Ordinal(5), 0x12), (Ordinal(6), 0x78), (Ordinal(5), 0x22)];
    let slots = image.import(&[("user32.dll", &imports)], true);
    assert_eq!(image.patch(), ["ClipCursor"; 2]);
    assert_eq!(image.values(&slots), [0xA2, 0x78, 0xA2]);

    // Some linkers and packers keep no table of names at all
    let mut image = Image::new();
    let imports = [(Name("GetCursorPos"), 0x11), (Name("GetDC"), 0x77)];
    let slots = image.import(&[("user32.dll", &imports)], false);
    assert_eq!(image.patch(), ["GetCursorPos"]);
    assert_eq!(image.values(&slots), [0xA1, 0x77]);
}

/// The compatibility layer of Windows has been there first, and keeps its addresses to itself
#[test]
fn function_of_the_compatibility_layer_is_replaced() {
    let layer = unsafe { LoadLibraryW(w!("apphelp.dll")) } as usize;
    let hook = Hook {
        dll: c"d3d9.dll",
        name: c"Direct3DCreate9",
        original: 0x14,
        replacement: 0xA4,
    };
    let patched = |functions: &[usize], keep_names: bool| {
        let mut image = Image::new();
        let of_somebody_else = [(Name("GetDC"), layer)];
        let imports = functions.iter().map(|f| (Name("PSGPError"), *f));
        let imports = imports.collect::<Vec<_>>();
        let dlls = [
            ("user32.dll", &of_somebody_else[..]),
            ("d3d9.dll", &imports),
        ];
        let slots = image.import(&dlls, keep_names);
        unsafe { patch_module(image.base(), &[hook]) };
        image
            .values(&slots)
            .into_iter()
            .map(|f| f as usize)
            .collect::<Vec<_>>()
    };
    assert_eq!(patched(&[0x77, layer], false), [layer, 0x77, 0xA4]);
    // Which one of them is it?
    assert_eq!(patched(&[layer, layer], false), [layer; 3]);
    // Nobody has to guess if there is a name
    assert_eq!(patched(&[layer], true), [layer; 2]);
}

/// The game modules are walked through again after every LoadLibrary
#[test]
fn second_pass_changes_nothing() {
    let mut image = Image::new();
    let slots = image.import(&[("user32.dll", &[(Name("ClipCursor"), 0x12)])], true);
    assert_eq!(image.patch(), ["ClipCursor"]);
    assert!(image.patch().is_empty());
    assert_eq!(image.values(&slots), [0xA2]);
}

#[test]
fn module_without_imports_is_fine() {
    assert!(Image::new().patch().is_empty());
}

/// The linkers of Borland, for one, and those who pack or protect a program leave tables that only make
/// sense to Windows, which goes by the addresses then
#[test]
fn strange_tables_do_no_harm() {
    let imports: [(&str, &[(Import, usize)]); 2] = [
        ("user32.dll", &[(Name("GetCursorPos"), 0x11)]),
        ("kernel32.dll", &[(Name("LoadLibraryA"), 0x13)]),
    ];
    // The places of the names: in the headers, right behind the module, and nowhere near it
    for names in [4, 8192, 0x7000_0000] {
        let mut image = Image::new();
        let slots = image.import(&imports, true);
        let first = image.import_table();
        unsafe { (*first).Anonymous.OriginalFirstThunk = names };
        assert_eq!(image.patch(), ["GetCursorPos", "LoadLibraryA"]);
        assert_eq!(image.values(&slots), [0xA1, 0xA3]);
    }

    // The same for a single name
    for name in [4, 8192, 0x7000_0000] {
        let mut image = Image::new();
        let slots = image.import(&imports, true);
        let names = unsafe { (*image.import_table()).Anonymous.OriginalFirstThunk };
        image.memory[names as usize / 4] = name;
        assert_eq!(image.patch(), ["GetCursorPos", "LoadLibraryA"]);
        assert_eq!(image.values(&slots), [0xA1, 0xA3]);
    }

    // For Windows the table ends here, too
    let mut image = Image::new();
    let slots = image.import(&imports, true);
    unsafe { (*image.import_table().add(1)).FirstThunk = 0 };
    assert_eq!(image.patch(), ["GetCursorPos"]);
    assert_eq!(image.values(&slots), [0xA1, 0x13]);

    // Somebody has wiped the headers
    let mut image = Image::new();
    let slots = image.import(&imports, true);
    unsafe {
        let dos = &mut *(image.base() as *mut IMAGE_DOS_HEADER);
        (dos.e_magic, dos.e_lfanew) = (0, 0x7000_0000);
    }
    assert!(image.patch().is_empty());
    assert_eq!(image.values(&slots), [0x11, 0x13]);
}

/// The functions are in another order than their names, and one of them has none
#[test]
fn export_gets_another_address() {
    let mut image = Image::new();
    let slots = image.export(&[0x10, 0x20, 0x30], &[(c"Create", 2), (c"Destroy", 0)]);
    let base = image.base();
    unsafe {
        let at = |distance| Some(base as usize + distance);
        assert_eq!(replace_export(base, c"Creat", base as usize + 0x99), None);
        assert_eq!(image.values(&slots), [0x10, 0x20, 0x30]);
        assert_eq!(
            replace_export(base, c"Create", base as usize + 0x99),
            at(0x30)
        );
        assert_eq!(image.values(&slots), [0x10, 0x20, 0x99]);
        assert_eq!(
            replace_export(base, c"Destroy", base as usize + 0x77),
            at(0x10)
        );
        assert_eq!(image.values(&slots), [0x77, 0x20, 0x99]);
    }
    let mut image = Image::new();
    let base = image.base();
    assert_eq!(
        unsafe { replace_export(base, c"Create", base as usize) },
        None
    );
}

#[test]
fn exported_functions_are_found() {
    let mut image = Image::new();
    image.export(&[0x10, 0x20, 0x30], &[(c"Create", 2), (c"Destroy", 0)]);
    let base = image.base();
    unsafe {
        assert_eq!(exported(base, c"Create"), base as usize + 0x30);
        assert_eq!(exported(base, c"Destroy"), base as usize + 0x10);
        assert_eq!(exported(base, c"Creat"), 0);
        assert_eq!(exported(null_mut(), c"Create"), 0);
        // An overlay has put its function there, and its module is below this one
        replace_export(base, c"Create", base as usize - 0x100);
        assert_eq!(exported(base, c"Create"), base as usize - 0x100);
    }
}

/// Some functions only have a name in the table, that of a function in another library
#[test]
fn exported_functions_of_other_libraries_are_found() {
    unsafe {
        let kernel32 = GetModuleHandleW(w!("kernel32.dll"));
        let ntdll = GetModuleHandleW(w!("ntdll.dll"));
        let expected = GetProcAddress(ntdll, s!("RtlAllocateHeap")).unwrap() as usize;
        assert_eq!(exported(kernel32.cast(), c"HeapAlloc"), expected);
    }
}

#[test]
fn only_modules_from_the_game_folder_count() {
    let game = Path::new(r"D:\Games\Some Game\player");
    for (path, expected) in [
        (r"D:\Games\Some Game\player\player.exe", true),
        (
            r"d:\games\some game\PLAYER\RenderEngines\CKDX9Rasterizer.dll",
            true,
        ),
        (r"D:\Games\Some Game\player2\other.dll", false),
        (r"D:\Games\Some Game\launcher.exe", false),
        (r"C:\Windows\SysWOW64\d3d9.dll", false),
    ] {
        assert_eq!(is_inside(Path::new(path), game), expected, "{path}");
    }
    // A game may have a drive of its own
    let drive = Path::new(r"E:\game.exe").parent().unwrap();
    for (path, expected) in [
        (r"E:\game.exe", true),
        (r"e:\engine\renderer.dll", true),
        (r"C:\Windows\SysWOW64\d3d9.dll", false),
    ] {
        assert_eq!(is_inside(Path::new(path), drive), expected, "{path}");
    }
}

/// The folder for temporary files has a short name on many machines, such as `C:\Users\RUNNER~1\…`
#[test]
fn short_names_mean_the_same_folder() {
    let long = env::temp_dir().join("A folder of the game with a long name");
    fs::create_dir_all(&long).unwrap();
    let text = |path: &Path| path.to_string_lossy().encode_utf16().collect::<Vec<_>>();
    let mut path = text(&long);
    path.push(0);
    let mut buf = [0u16; 512];
    let len = unsafe { GetShortPathNameW(path.as_ptr(), buf.as_mut_ptr(), 512) } as usize;
    let short = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
    let usual = |path: &Path| usual_path(&path.to_string_lossy());
    let expected = usual(&long);
    assert!(expected.ends_with("A folder of the game with a long name"));
    assert_eq!(usual(&short), expected, "from {short:?}");

    for path in [r"C:\nowhere\GAME~1", r"C:\nowhere\Some Game"] {
        assert_eq!(usual_path(path), Path::new(path));
    }
}

/// Windows does not touch such a path, so a program can have names that are too long or too strange
#[test]
fn prefix_of_a_path_means_the_same_folder() {
    let own = module_path(null_mut());
    let verbatim = fs::canonicalize(&own).unwrap();
    let verbatim = verbatim.to_string_lossy();
    assert!(verbatim.starts_with(r"\\?\"), "{verbatim}");
    let text = |path: &Path| path.to_string_lossy().to_lowercase();
    assert_eq!(text(&usual_path(&verbatim)), text(&own));

    // Without the prefix nobody would find these
    for path in [
        r"\\?\Volume{0}\Games",
        r"\\?\UNC\server\Games",
        r"\\server\Games",
    ] {
        assert_eq!(usual_path(path), Path::new(path));
    }
}

#[test]
fn module_that_is_gone_is_left_alone() {
    unsafe {
        let name = w!("lz32.dll");
        assert!(GetModuleHandleW(name).is_null(), "somebody needs it");
        let module = LoadLibraryW(name);
        assert_eq!(hold(module, || 1), Some(1));
        // Nobody holds it any longer than that
        FreeLibrary(module);
        assert!(GetModuleHandleW(name).is_null());
        assert_eq!(hold(module, || 1), None);
    }
}

/// Two threads load a library each, and both patch the modules of the game
#[test]
fn threads_can_write_into_the_same_page() {
    let page = unsafe { VirtualAlloc(null(), 4096, MEM_COMMIT, PAGE_READONLY) };
    let slots = page as usize;
    let write = move |index: usize| {
        for value in 0..20_000 {
            unsafe { write_pointer((slots as *mut usize).add(index), value) };
        }
    };
    let threads = [0, 1].map(|index| thread::spawn(move || write(index)));
    threads.into_iter().for_each(|t| t.join().unwrap());
    let values = unsafe { *(slots as *const [usize; 2]) };
    assert_eq!(values, [19_999; 2]);
}

/// This memory belongs to nobody
#[test]
fn place_that_cannot_be_changed_is_left_alone() {
    unsafe {
        let page = VirtualAlloc(null(), 4096, MEM_RESERVE, PAGE_READONLY);
        assert!(!write_pointer(page as *mut usize, 1));
        let page = VirtualAlloc(page, 4096, MEM_COMMIT, PAGE_READONLY);
        assert!(write_pointer(page as *mut usize, 1));
        assert_eq!(*(page as *const usize), 1);
    }
}

#[test]
fn every_module_of_the_process_is_found() {
    let found = modules().collect::<Vec<_>>();
    assert!(!found.contains(&null_mut()));
    for name in [null(), w!("kernel32.dll"), w!("user32.dll")] {
        let module = unsafe { GetModuleHandleW(name) };
        assert!(found.contains(&module), "{}", module_name(module));
    }
}

/// To another game the test itself is a foreign module, unlike the libraries of Windows
#[test]
fn foreign_modules_are_found() {
    let own = module_path(null_mut());
    let name = own.file_name().unwrap().to_string_lossy();
    let found = foreign_modules(Path::new(r"C:\nowhere"));
    assert!(found.iter().any(|module| *module == name), "{found:?}");
    assert!(!found.iter().any(|m| m.eq_ignore_ascii_case("kernel32.dll")));
    let found = foreign_modules(own.parent().unwrap());
    assert!(!found.iter().any(|module| *module == name), "{found:?}");
}

#[test]
fn jumps_at_the_beginning_of_a_function_are_followed() {
    fn function() {}
    let function = function as fn() as usize;
    let own = module_path(null_mut());
    let own = own.file_name().unwrap().to_string_lossy();
    unsafe { assert_eq!(runs_in(function), own) };

    // Pieces of code that belong to nobody, each of them with a jump to the one before
    let pointer = function;
    let mut indirect = [0u8; 6];
    indirect[..2].copy_from_slice(&[0xff, 0x25]);
    indirect[2..].copy_from_slice(&(&raw const pointer as usize).to_le_bytes());
    let jump = |from: *const u8, to: *const u8| {
        let [a, b, c, d] = (to as usize).wrapping_sub(from as usize + 5).to_le_bytes();
        [0xe9, a, b, c, d]
    };
    let mut far = [0u8; 6];
    let code = jump(far.as_ptr(), indirect.as_ptr());
    far[..5].copy_from_slice(&code);
    // Windows leaves room for a long jump before a function, and for a short one back to it
    let mut short = [0, 0, 0, 0, 0, 0xeb, 0xf9, 0, 0, 0, 0];
    let code = jump(short.as_ptr(), far.as_ptr());
    short[..5].copy_from_slice(&code);
    for code in [&indirect[..], &far, &short[5..]] {
        unsafe { assert_eq!(runs_in(code.as_ptr() as usize), own) };
    }

    let nowhere = [0x90u8; 6];
    unsafe { assert_eq!(runs_in(nowhere.as_ptr() as usize), "unknown code") };
}
