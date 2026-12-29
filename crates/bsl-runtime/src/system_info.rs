//! `СистемнаяИнформация` and special folder helpers.

use crate::error::RuntimeError;
use crate::heap::HeapObject;
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{Value, ValueTag};

fn bsl(message: impl Into<String>) -> RuntimeError {
    RuntimeError::Bsl(message.into())
}

fn os_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "linux" => "Linux",
        "macos" => "macOS",
        other => other,
    }
}

fn user_name() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "user".to_string())
}

fn uptime_milliseconds() -> i64 {
    #[cfg(windows)]
    unsafe {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetTickCount64() -> u64;
        }
        let value = GetTickCount64() as i64;
        return value.max(1);
    }
    #[cfg(not(windows))]
    {
        if let Ok(text) = std::fs::read_to_string("/proc/uptime") {
            if let Some(first) = text.split_whitespace().next() {
                if let Ok(seconds) = first.parse::<f64>() {
                    return (seconds * 1000.0) as i64;
                }
            }
        }
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or(1)
    }
}

fn logical_drives() -> Vec<String> {
    #[cfg(windows)]
    {
        let mut drives = Vec::new();
        for letter in b'A'..=b'Z' {
            let root = format!("{}:\\", letter as char);
            if std::path::Path::new(&root).exists() {
                drives.push(root);
            }
        }
        if drives.is_empty() {
            drives.push("C:\\".to_string());
        }
        drives
    }
    #[cfg(not(windows))]
    {
        vec!["/".to_string()]
    }
}

pub fn special_folder_path(folder: &str) -> String {
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
    let appdata = std::env::var("APPDATA")
        .unwrap_or_else(|_| format!("{home}/AppData/Roaming"));
    let local = std::env::var("LOCALAPPDATA")
        .unwrap_or_else(|_| format!("{home}/AppData/Local"));
    let program_data = std::env::var("ProgramData").unwrap_or_else(|_| {
        if cfg!(windows) {
            "C:\\ProgramData".to_string()
        } else {
            "/usr/share".to_string()
        }
    });
    let normalized = ops::lower_name(folder);
    let path = match normalized.as_str() {
        "моидокументы" | "mydocuments" => join_home(&home, "Documents"),
        "данныеприложений" | "applicationdata" => appdata,
        "локальныйкаталогданныхприложений" | "localapplicationdata" => local,
        "рабочийстол" | "desktop" | "каталограбочийстол" | "commondesktop" => {
            join_home(&home, "Desktop")
        }
        "моямузыка" | "mymusic" => join_home(&home, "Music"),
        "моирисунки" | "mypictures" => join_home(&home, "Pictures"),
        "моивидеозаписи" | "myvideos" => join_home(&home, "Videos"),
        "шаблоны" | "templates" => format!("{appdata}/Microsoft/Windows/Templates"),
        "общиешаблоны" | "commontemplates" => {
            format!("{program_data}/Microsoft/Windows/Templates")
        }
        "профильпользователя" | "userprofile" => home,
        "общийкаталогданныхприложений" | "общийкаталогданныхприложения"
        | "commonapplicationdata" => program_data,
        _ => home,
    };
    path.trim_end_matches(['/', '\\']).to_string()
}

fn join_home(home: &str, suffix: &str) -> String {
    let sep = if cfg!(windows) { '\\' } else { '/' };
    format!("{}{}{}", home.trim_end_matches(['/', '\\']), sep, suffix)
}

pub(crate) fn new_system_info_object(rt: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    if !args.is_empty() {
        return Err(bsl(
            "Слишком много фактических параметров для конструктора СистемнаяИнформация",
        ));
    }
    let id = rt.heap.alloc(HeapObject::SystemInfo);
    Ok(Value::obj(id))
}

pub(crate) fn system_info_get_property(
    rt: &mut Runtime,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let lower = ops::lower_name(name);
    let value = match lower.as_str() {
        "версия" | "version" => rt.alloc_string("2.0.0"),
        "версияос" | "osversion" => rt.alloc_string(os_name()),
        "пользовательос" | "osuser" => {
            let user = user_name();
            rt.alloc_string(&user)
        }
        "это64битнаяоперационнаясистема" | "is64bitos" => Value::bool(usize::BITS == 64),
        "типплатформы" | "platformtype" => {
            let value = match (cfg!(windows), usize::BITS == 64) {
                (true, true) => "Windows_x86_64",
                (true, false) => "Windows_x86",
                (false, true) => "Linux_x86_64",
                (false, false) => "Linux_x86",
            };
            rt.alloc_enum_value("ТипПлатформы", value)
        }
        "количествопроцессоров" | "processorcount" => {
            let count = std::thread::available_parallelism()
                .map(|value| value.get())
                .unwrap_or(1) as i64;
            Value::int(count)
        }
        "размерсистемнойстраницы" | "systempagesize" => Value::int(4096),
        "uptimems" | "времяработысмоментазагрузки" => {
            Value::int(uptime_milliseconds())
        }
        "именалогическихдисков" | "logicaldrives" => {
            let drives = logical_drives();
            let values = drives
                .iter()
                .map(|drive| rt.alloc_string(drive))
                .collect();
            rt.alloc_array(values)
        }
        "полнаякоманднаястрока" | "fullcommandline" => {
            let mut parts: Vec<String> = std::env::args().collect();
            if let Some(script) = rt.start_script_path.clone() {
                if !parts.iter().any(|part| part == &script) {
                    parts.push(script);
                }
            }
            let line = parts.join(" ");
            rt.alloc_string(&line)
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

pub(crate) fn is_system_info_method(name: &str) -> bool {
    matches!(
        ops::lower_name(name).as_str(),
        "получитьпутьпапки" | "getfolderpath"
    )
}

pub(crate) fn call_system_info_method(
    rt: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    match ops::lower_name(name).as_str() {
        "получитьпутьпапки" | "getfolderpath" => {
            if args.is_empty() || args.len() > 1 {
                return Err(RuntimeError::TypeMismatch {
                    expected: "1 аргумент",
                    actual: args.len().to_string(),
                });
            }
            let folder = folder_name(rt, args[0])?;
            let path = special_folder_path(&folder);
            Ok(rt.alloc_string(&path))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

fn folder_name(rt: &Runtime, value: Value) -> Result<String, RuntimeError> {
    if value.tag() == ValueTag::Str {
        return ops::decode_string(&rt.heap, value);
    }
    if let Some(id) = value.as_obj() {
        if let Ok(HeapObject::EnumValue {
            enum_name,
            value_name,
        }) = rt.heap.get(id)
        {
            if ops::names_equal_ci(enum_name, "СпециальнаяПапка") {
                return Ok(value_name.clone());
            }
        }
    }
    Err(RuntimeError::TypeMismatch {
        expected: "СпециальнаяПапка",
        actual: ops::type_name(&rt.heap, value),
    })
}
