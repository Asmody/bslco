//! `ИнформацияОДиске` / drive information object.

use crate::error::RuntimeError;
use crate::heap::HeapObject;
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{Value, ValueTag};

#[derive(Debug, Clone, PartialEq)]
pub struct DriveInfoState {
    pub root: String,
}

fn normalize_root(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let bytes = trimmed.as_bytes();
    if cfg!(windows) && trimmed.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return format!("{}:\\", trimmed);
    }
    if !trimmed.ends_with('/') && !trimmed.ends_with('\\') {
        if cfg!(windows) {
            format!("{trimmed}\\")
        } else {
            format!("{trimmed}/")
        }
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn new_drive_info_object(
    rt: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() != 1 {
        return Err(RuntimeError::TypeMismatch {
            expected: "1 аргумент",
            actual: args.len().to_string(),
        });
    }
    let arg = args[0];
    let raw = if arg.tag() == ValueTag::Str {
        ops::decode_string(&rt.heap, arg)?
    } else if matches!(
        arg.tag(),
        ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
    ) {
        String::new()
    } else {
        return Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(&rt.heap, arg),
        });
    };
    let root = normalize_root(&raw);
    let id = rt
        .heap
        .alloc(HeapObject::DriveInfo(DriveInfoState { root }));
    Ok(Value::obj(id))
}

struct DiskFacts {
    available: i64,
    total_free: i64,
    total_size: i64,
    ready: bool,
    fs_name: String,
    volume_label: String,
    drive_type: String,
}

fn disk_facts(root: &str) -> DiskFacts {
    if root.is_empty() {
        return DiskFacts {
            available: 0,
            total_free: 0,
            total_size: 0,
            ready: false,
            fs_name: String::new(),
            volume_label: String::new(),
            drive_type: "Unknown".to_string(),
        };
    }
    #[cfg(windows)]
    {
        return windows_disk_facts(root);
    }
    #[cfg(not(windows))]
    {
        let ready = std::path::Path::new(root).exists();
        DiskFacts {
            available: 0,
            total_free: 0,
            total_size: 0,
            ready,
            fs_name: if ready {
                "ext4".to_string()
            } else {
                String::new()
            },
            volume_label: String::new(),
            drive_type: if ready {
                "Fixed".to_string()
            } else {
                "Unknown".to_string()
            },
        }
    }
}

#[cfg(windows)]
fn windows_disk_facts(root: &str) -> DiskFacts {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            directory_name: *const u16,
            free_bytes_available: *mut u64,
            total_bytes: *mut u64,
            total_free_bytes: *mut u64,
        ) -> i32;
        fn GetVolumeInformationW(
            root_path_name: *const u16,
            volume_name_buffer: *mut u16,
            volume_name_size: u32,
            volume_serial_number: *mut u32,
            maximum_component_length: *mut u32,
            file_system_flags: *mut u32,
            file_system_name_buffer: *mut u16,
            file_system_name_size: u32,
        ) -> i32;
        fn GetDriveTypeW(root_path_name: *const u16) -> u32;
    }
    let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
    let mut available = 0u64;
    let mut total = 0u64;
    let mut free = 0u64;
    let free_ok =
        unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, &mut total, &mut free) != 0 };
    let mut volume_name = [0u16; 261];
    let mut fs_name = [0u16; 261];
    let mut serial = 0u32;
    let mut max_component = 0u32;
    let mut flags = 0u32;
    let volume_ok = unsafe {
        GetVolumeInformationW(
            wide.as_ptr(),
            volume_name.as_mut_ptr(),
            volume_name.len() as u32,
            &mut serial,
            &mut max_component,
            &mut flags,
            fs_name.as_mut_ptr(),
            fs_name.len() as u32,
        ) != 0
    };
    let volume_label = if volume_ok {
        let end = volume_name
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(volume_name.len());
        String::from_utf16_lossy(&volume_name[..end])
    } else {
        String::new()
    };
    let fs_name = if volume_ok {
        let end = fs_name
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(fs_name.len());
        String::from_utf16_lossy(&fs_name[..end])
    } else if std::path::Path::new(root).exists() {
        "NTFS".to_string()
    } else {
        String::new()
    };
    let drive_code = unsafe { GetDriveTypeW(wide.as_ptr()) };
    let drive_type = match drive_code {
        2 => "Removable",
        3 => "Fixed",
        4 => "Network",
        5 => "CDRom",
        6 => "RamDisk",
        _ => "Unknown",
    }
    .to_string();
    let ready = free_ok || std::path::Path::new(root).exists();
    DiskFacts {
        available: available as i64,
        total_free: free as i64,
        total_size: total as i64,
        ready,
        fs_name,
        volume_label,
        drive_type,
    }
}

pub(crate) fn drive_info_get_property(
    rt: &mut Runtime,
    id: crate::value::ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let state = match rt.heap.get(id)? {
        HeapObject::DriveInfo(state) => state.clone(),
        _ => return Ok(None),
    };
    let facts = disk_facts(&state.root);
    let value = match ops::lower_name(name).as_str() {
        "доступно" | "availablefreespace" => Value::int(facts.available),
        "имяфс" | "driveformat" => rt.alloc_string(&facts.fs_name),
        "типдиска" | "drivetype" => rt.alloc_string(&facts.drive_type),
        "готов" | "isready" => Value::bool(facts.ready),
        "имя" | "name" => rt.alloc_string(&state.root),
        "корневойкаталог" | "rootdirectory" => {
            let path = rt.alloc_string(&state.root);
            let structure = rt.alloc_structure_with(vec![("Путь".to_string(), path)]);
            structure
        }
        "общийобъемсвободногоместа" | "totalfreespace" => {
            Value::int(facts.total_free)
        }
        "размердиска" | "totalsize" => Value::int(facts.total_size),
        "меткатома" | "volumelabel" => rt.alloc_string(&facts.volume_label),
        _ => return Ok(None),
    };
    Ok(Some(value))
}
