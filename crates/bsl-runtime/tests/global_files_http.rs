use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bsl_runtime::{type_name, value_to_string, HeapObject, Runtime, Value, ValueTag};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);
static CWD_LOCK: Mutex<()> = Mutex::new(());

const IMAGE_BYTES: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0xFF, 0x42,
];

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_global_files_http_{name}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn s(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_string(text)
}

fn text_of(rt: &Runtime, value: Value) -> String {
    value_to_string(&rt.heap, value).expect("value_to_string")
}

fn member(rt: &mut Runtime, object: Value, name: &str) -> Value {
    rt.member_get(object, name)
        .unwrap_or_else(|error| panic!("member_get {name}: {error}"))
}

fn member_text(rt: &mut Runtime, object: Value, name: &str) -> String {
    let value = member(rt, object, name);
    text_of(rt, value)
}

fn member_int(rt: &mut Runtime, object: Value, name: &str) -> i64 {
    let value = member(rt, object, name);
    value
        .as_int()
        .unwrap_or_else(|| panic!("member {name} is not int: {value:?}"))
}

fn call(rt: &mut Runtime, object: Value, name: &str, args: &[Value]) -> Value {
    rt.call_method(object, name, args)
        .unwrap_or_else(|error| panic!("call_method {name}: {error}"))
}

fn array_items(rt: &Runtime, value: Value) -> Vec<Value> {
    let id = value.as_obj().expect("array object");
    match rt.heap.get(id).expect("array heap object") {
        HeapObject::Array(items) => items.clone(),
        other => panic!("expected array, got {other:?}"),
    }
}

fn binary_bytes(rt: &Runtime, value: Value) -> Vec<u8> {
    let id = value.as_obj().expect("binary object");
    match rt.heap.get(id).expect("binary heap object") {
        HeapObject::BinaryData(state) => state.data.clone(),
        other => panic!("expected binary data, got {other:?}"),
    }
}

fn file_names(rt: &mut Runtime, array: Value) -> Vec<String> {
    array_items(rt, array)
        .into_iter()
        .map(|item| {
            assert_eq!(type_name(&rt.heap, item), "Файл");
            member_text(rt, item, "Имя")
        })
        .collect()
}

struct CurrentDirGuard {
    previous: PathBuf,
}

impl CurrentDirGuard {
    fn enter(path: &Path) -> Self {
        let previous = std::env::current_dir().expect("current_dir");
        std::env::set_current_dir(path).expect("set_current_dir");
        Self { previous }
    }
}

impl Drop for CurrentDirGuard {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.previous);
    }
}

struct LocalHttpServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl LocalHttpServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local server");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let addr = listener.local_addr().expect("local addr");
        let stop = Arc::new(AtomicBool::new(false));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop_thread = stop.clone();
        let requests_thread = requests.clone();
        let handle = thread::spawn(move || {
            while !stop_thread.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                        let mut buffer = Vec::new();
                        let mut chunk = [0u8; 1024];
                        loop {
                            match stream.read(&mut chunk) {
                                Ok(0) => break,
                                Ok(read) => {
                                    buffer.extend_from_slice(&chunk[..read]);
                                    if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let request = String::from_utf8_lossy(&buffer);
                        let first_line = request.lines().next().unwrap_or("").to_string();
                        requests_thread.lock().unwrap().push(first_line.clone());
                        let mut parts = first_line.split_whitespace();
                        let method = parts.next().unwrap_or("");
                        let path = parts.next().unwrap_or("");
                        let path = path.split('?').next().unwrap_or(path);
                        let (status, body): (&str, &[u8]) = match (method, path) {
                            ("GET", "/get") => (
                                "200 OK",
                                b"{\"p1\": \"v1\", \"p2\": \"v2\", \"ok\": true}".as_slice(),
                            ),
                            ("GET", "/image") => ("200 OK", IMAGE_BYTES),
                            ("DELETE", "/image") => {
                                ("405 Method Not Allowed", b"Method Not Allowed".as_slice())
                            }
                            ("GET", "/move-ok") => ("200 OK", b"move-ok-payload".as_slice()),
                            ("DELETE", "/move-ok") => ("200 OK", b"".as_slice()),
                            ("GET", "/move-fail") => ("200 OK", b"move-fail-payload".as_slice()),
                            ("DELETE", "/move-fail") => {
                                ("405 Method Not Allowed", b"Method Not Allowed".as_slice())
                            }
                            _ => ("404 Not Found", b"Not Found".as_slice()),
                        };
                        let header = format!(
                            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(body);
                        let _ = stream.flush();
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            stop,
            handle: Some(handle),
            requests,
        }
    }

    fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn port(&self) -> i64 {
        i64::from(self.addr.port())
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for LocalHttpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct SilentServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl SilentServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind silent server");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let addr = listener.local_addr().expect("local addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let handle = thread::spawn(move || {
            let mut held: Option<std::net::TcpStream> = None;
            while !stop_thread.load(Ordering::SeqCst) {
                if held.is_none() {
                    match listener.accept() {
                        Ok((stream, _)) => held = Some(stream),
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2));
                            continue;
                        }
                        Err(_) => break,
                    }
                }
                thread::sleep(Duration::from_millis(5));
            }
        });
        Self {
            addr,
            stop,
            handle: Some(handle),
        }
    }

    fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for SilentServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[test]
fn all_files_mask_and_wildcard_star_dot_star_matches_all_files() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let mask = rt
        .call_builtin("ПолучитьМаскуВсеФайлы", &[])
        .expect("ПолучитьМаскуВсеФайлы");
    let expected = if cfg!(windows) { "*.*" } else { "*" };
    assert_eq!(text_of(&rt, mask), expected);

    let dir = temp_dir("all_mask");
    fs::write(dir.join("with_ext.txt"), "1").unwrap();
    fs::write(dir.join("noext"), "2").unwrap();
    let dir_value = s(&mut rt, &dir.to_string_lossy());
    let mask = mask_text(&mut rt);
    let mask_value = s(&mut rt, &mask);
    let found = rt
        .call_builtin("НайтиФайлы", &[dir_value, mask_value])
        .expect("НайтиФайлы with all mask");
    let names = file_names(&mut rt, found);
    assert_eq!(names, vec!["noext".to_string(), "with_ext.txt".to_string()]);

    // Even on non-Windows, the Windows wildcard spelling matches all files
    // including extensionless ones.
    let star_dot_star = s(&mut rt, "*.*");
    let dir_value = s(&mut rt, &dir.to_string_lossy());
    let found = rt
        .call_builtin("НайтиФайлы", &[dir_value, star_dot_star])
        .expect("НайтиФайлы with *.*");
    assert_eq!(file_names(&mut rt, found).len(), 2);

    let _ = fs::remove_dir_all(&dir);
}

fn mask_text(rt: &mut Runtime) -> String {
    let mask = rt
        .call_builtin("ПолучитьМаскуВсеФайлы", &[])
        .expect("ПолучитьМаскуВсеФайлы");
    text_of(rt, mask)
}

#[test]
fn find_files_supports_file_directory_missing_masks_recursive_and_relative_paths() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("find");
    fs::write(dir.join("a.txt"), "a").unwrap();
    fs::write(dir.join("b.txt"), "b").unwrap();
    fs::write(dir.join("c.log"), "c").unwrap();
    fs::write(dir.join("plain"), "p").unwrap();
    let sub = dir.join("sub");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("d.txt"), "d").unwrap();
    fs::write(sub.join("e.log"), "e").unwrap();

    // 1 arg existing file returns exact sanitized input path, not canonicalized.
    let exact_path = dir.join("sub").join("..").join("a.txt");
    let exact_text = exact_path.to_string_lossy().to_string();
    let noisy = format!("{exact_text}\0ignored-tail");
    let noisy_value = s(&mut rt, &noisy);
    let found = rt
        .call_builtin("НайтиФайлы", &[noisy_value])
        .expect("НайтиФайлы(file)");
    let items = array_items(&rt, found);
    assert_eq!(items.len(), 1);
    assert_eq!(type_name(&rt.heap, items[0]), "Файл");
    assert_eq!(member_text(&mut rt, items[0], "ПолноеИмя"), exact_text);
    assert!(!member_text(&mut rt, items[0], "ПолноеИмя").contains('\0'));

    // 1 arg directory uses all-files mask, immediate files only, deterministic.
    let dir_value = s(&mut rt, &format!("{}\0tail", dir.to_string_lossy()));
    let found = rt
        .call_builtin("НайтиФайлы", &[dir_value])
        .expect("НайтиФайлы(dir)");
    assert_eq!(
        file_names(&mut rt, found),
        vec![
            "a.txt".to_string(),
            "b.txt".to_string(),
            "c.log".to_string(),
            "plain".to_string(),
        ]
    );

    // 1 arg nonexistent -> empty array.
    let missing = s(&mut rt, &dir.join("missing").to_string_lossy());
    let found = rt
        .call_builtin("НайтиФайлы", &[missing])
        .expect("НайтиФайлы(missing)");
    assert_eq!(array_items(&rt, found).len(), 0);

    // 2 args dir + mask -> immediate files matching mask only.
    let mask_txt = s(&mut rt, "*.txt");
    let dir_value = s(&mut rt, &dir.to_string_lossy());
    let found = rt
        .call_builtin("НайтиФайлы", &[dir_value, mask_txt])
        .expect("НайтиФайлы(dir, *.txt)");
    assert_eq!(
        file_names(&mut rt, found),
        vec!["a.txt".to_string(), "b.txt".to_string()]
    );
    let mask_txt = s(&mut rt, "*.txt");
    let missing = s(&mut rt, &dir.join("missing").to_string_lossy());
    let found = rt
        .call_builtin("НайтиФайлы", &[missing, mask_txt])
        .expect("НайтиФайлы(missing, mask)");
    assert_eq!(array_items(&rt, found).len(), 0);

    // 2 args with `..` directory component resolves through the OS.
    let parent = s(&mut rt, &sub.join("..").to_string_lossy());
    let mask_txt = s(&mut rt, "*.txt");
    let found = rt
        .call_builtin("НайтиФайлы", &[parent, mask_txt])
        .expect("НайтиФайлы(.., *.txt)");
    assert_eq!(
        file_names(&mut rt, found),
        vec!["a.txt".to_string(), "b.txt".to_string()]
    );

    // 3rd arg truthy traverses subdirectories; falsey stays immediate.
    let dir_value = s(&mut rt, &dir.to_string_lossy());
    let mask_txt = s(&mut rt, "*.txt");
    let found = rt
        .call_builtin("НайтиФайлы", &[dir_value, mask_txt, Value::bool(true)])
        .expect("НайтиФайлы recursive");
    let mut recursive_names = file_names(&mut rt, found);
    recursive_names.sort();
    assert_eq!(
        recursive_names,
        vec![
            "a.txt".to_string(),
            "b.txt".to_string(),
            "d.txt".to_string()
        ]
    );
    let dir_value = s(&mut rt, &dir.to_string_lossy());
    let mask_txt = s(&mut rt, "*.txt");
    let found = rt
        .call_builtin("НайтиФайлы", &[dir_value, mask_txt, Value::bool(false)])
        .expect("НайтиФайлы non-recursive");
    assert_eq!(
        file_names(&mut rt, found),
        vec!["a.txt".to_string(), "b.txt".to_string()]
    );

    // 3rd arg with omitted mask still works via Undefined/Omitted handling.
    let dir_value = s(&mut rt, &dir.to_string_lossy());
    let found = rt
        .call_builtin(
            "НайтиФайлы",
            &[dir_value, Value::omitted(), Value::bool(true)],
        )
        .expect("НайтиФайлы recursive with omitted mask");
    assert_eq!(array_items(&rt, found).len(), 6);

    // Arity errors still surface.
    assert!(rt.call_builtin("НайтиФайлы", &[]).is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn delete_files_handles_file_directories_masks_and_missing_paths() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("delete");
    let file = dir.join("file.bin");
    fs::write(&file, "data").unwrap();
    let file_value = s(&mut rt, &file.to_string_lossy());
    rt.call_builtin("УдалитьФайлы", &[file_value])
        .expect("УдалитьФайлы(file)");
    assert!(!file.exists());
    // Deleting a missing path is a no-op.
    let file_value = s(&mut rt, &file.to_string_lossy());
    rt.call_builtin("УдалитьФайлы", &[file_value])
        .expect("УдалитьФайлы(missing)");

    // 1 arg directory removes recursively, NUL-safe.
    let tree = dir.join("tree");
    fs::create_dir_all(tree.join("nested")).unwrap();
    fs::write(tree.join("one.txt"), "1").unwrap();
    fs::write(tree.join("nested").join("two.txt"), "2").unwrap();
    let tree_value = s(&mut rt, &format!("{}\0tail", tree.to_string_lossy()));
    rt.call_builtin("УдалитьФайлы", &[tree_value])
        .expect("УдалитьФайлы(directory)");
    assert!(!tree.exists());

    // 2 args dir+mask deletes matching immediate files and leaves the rest.
    let masked = dir.join("masked");
    fs::create_dir_all(masked.join("sub")).unwrap();
    fs::write(masked.join("remove.txt"), "r").unwrap();
    fs::write(masked.join("keep.log"), "k").unwrap();
    fs::write(masked.join("sub").join("nested.txt"), "n").unwrap();
    let masked_value = s(&mut rt, &masked.to_string_lossy());
    let mask_value = s(&mut rt, "*.txt");
    rt.call_builtin("УдалитьФайлы", &[masked_value, mask_value])
        .expect("УдалитьФайлы(dir, mask)");
    assert!(!masked.join("remove.txt").exists());
    assert!(masked.join("keep.log").exists());
    assert!(masked.join("sub").join("nested.txt").exists());

    // Missing directory with mask is a no-op and must not throw.
    let missing_value = s(&mut rt, &dir.join("missing").to_string_lossy());
    let mask_value = s(&mut rt, "*.txt");
    rt.call_builtin("УдалитьФайлы", &[missing_value, mask_value])
        .expect("УдалитьФайлы(missing, mask)");
    // Existing file path with mask is also safe.
    let masked_value = s(&mut rt, &masked.join("keep.log").to_string_lossy());
    let mask_value = s(&mut rt, "*.log");
    rt.call_builtin("УдалитьФайлы", &[masked_value, mask_value])
        .expect("УдалитьФайлы(file, mask)");
    assert!(
        masked.join("keep.log").exists(),
        "file-as-directory mask must not delete"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn copy_and_move_local_files_support_overwrite_create_and_missing_errors() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("copy_move");
    let source = dir.join("source.bin");
    let payload: &[u8] = &[0x00, 0x01, 0x02, 0xFF, 0xFE, b'A', 0x0D, 0x0A];
    fs::write(&source, payload).unwrap();

    // Copy creates a new binary-identical file.
    let copy_dest = dir.join("copy.bin");
    let src_value = s(&mut rt, &format!("{}\0tail", source.to_string_lossy()));
    let dest_value = s(&mut rt, &copy_dest.to_string_lossy());
    rt.call_builtin("КопироватьФайл", &[src_value, dest_value])
        .expect("КопироватьФайл create");
    assert_eq!(fs::read(&copy_dest).unwrap(), payload);
    assert!(source.exists(), "copy must not remove source");

    // Copy overwrites an existing longer destination.
    fs::write(&copy_dest, vec![b'Z'; 64]).unwrap();
    let src_value = s(&mut rt, &source.to_string_lossy());
    let dest_value = s(&mut rt, &copy_dest.to_string_lossy());
    rt.call_builtin("КопироватьФайл", &[src_value, dest_value])
        .expect("КопироватьФайл overwrite");
    assert_eq!(fs::read(&copy_dest).unwrap(), payload);

    // Missing source raises a BSL error.
    let missing = dir.join("missing.bin");
    let src_value = s(&mut rt, &missing.to_string_lossy());
    let dest_value = s(&mut rt, &dir.join("never.bin").to_string_lossy());
    let error = rt
        .call_builtin("КопироватьФайл", &[src_value, dest_value])
        .expect_err("copy missing source must fail");
    assert!(
        error.to_string().to_lowercase().contains("не найден"),
        "error: {error}"
    );
    assert!(!dir.join("never.bin").exists());

    // Move to new path removes source and keeps content.
    let moved = dir.join("moved.bin");
    let src_value = s(&mut rt, &source.to_string_lossy());
    let dest_value = s(&mut rt, &moved.to_string_lossy());
    rt.call_builtin("ПереместитьФайл", &[src_value, dest_value])
        .expect("ПереместитьФайл new");
    assert!(!source.exists());
    assert_eq!(fs::read(&moved).unwrap(), payload);

    // Move overwrites existing destination and removes source.
    let overwrite_dest = dir.join("overwrite.bin");
    fs::write(&overwrite_dest, vec![b'Q'; 128]).unwrap();
    let second_source = dir.join("second.bin");
    fs::write(&second_source, b"second").unwrap();
    let src_value = s(&mut rt, &second_source.to_string_lossy());
    let dest_value = s(&mut rt, &overwrite_dest.to_string_lossy());
    rt.call_builtin("ПереместитьФайл", &[src_value, dest_value])
        .expect("ПереместитьФайл overwrite");
    assert!(!second_source.exists());
    assert_eq!(fs::read(&overwrite_dest).unwrap(), b"second");

    // Missing source raises and preserves an existing destination.
    let preserved_dest = dir.join("preserved.bin");
    fs::write(&preserved_dest, b"keep-existing").unwrap();
    let missing_value = s(&mut rt, &missing.to_string_lossy());
    let dest_value = s(&mut rt, &preserved_dest.to_string_lossy());
    let error = rt
        .call_builtin("ПереместитьФайл", &[missing_value, dest_value])
        .expect_err("move missing source must fail");
    assert!(
        error.to_string().to_lowercase().contains("не найден"),
        "error: {error}"
    );
    assert_eq!(fs::read(&preserved_dest).unwrap(), b"keep-existing");

    let missing_value = s(&mut rt, &missing.to_string_lossy());
    let dest_value = s(&mut rt, &dir.join("never2.bin").to_string_lossy());
    let error = rt
        .call_builtin("ПереместитьФайл", &[missing_value, dest_value])
        .expect_err("move missing source must fail");
    assert!(
        error.to_string().to_lowercase().contains("не найден"),
        "error: {error}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn filesystem_globals_handle_relative_paths_and_dot_components() {
    let _cwd_lock = CWD_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = temp_dir("relative");
    let rel = dir.join("rel");
    fs::create_dir_all(rel.join("sub")).unwrap();
    fs::write(rel.join("a.txt"), "a").unwrap();
    fs::write(rel.join("plain"), "p").unwrap();
    fs::write(rel.join("sub").join("b.txt"), "b").unwrap();
    {
        let _guard = CurrentDirGuard::enter(&dir);
        let mut rt = Runtime::new();
        rt.install_standard_globals();

        let rel_dir = s(&mut rt, "rel");
        let found = rt
            .call_builtin("НайтиФайлы", &[rel_dir])
            .expect("НайтиФайлы relative dir");
        assert_eq!(
            file_names(&mut rt, found),
            vec!["a.txt".to_string(), "plain".to_string()]
        );

        let rel_dir = s(&mut rt, "rel");
        let mask = s(&mut rt, "*.txt");
        let found = rt
            .call_builtin("НайтиФайлы", &[rel_dir, mask, Value::bool(true)])
            .expect("НайтиФайлы relative recursive");
        let mut names = file_names(&mut rt, found);
        names.sort();
        assert_eq!(names, vec!["a.txt".to_string(), "b.txt".to_string()]);

        let exact = s(&mut rt, "rel/../rel/a.txt");
        let found = rt
            .call_builtin("НайтиФайлы", &[exact])
            .expect("НайтиФайлы relative dotdot file");
        let items = array_items(&rt, found);
        assert_eq!(items.len(), 1);
        assert_eq!(
            member_text(&mut rt, items[0], "ПолноеИмя"),
            "rel/../rel/a.txt"
        );

        let src = s(&mut rt, "rel/a.txt");
        let dst = s(&mut rt, "rel/copy.txt");
        rt.call_builtin("КопироватьФайл", &[src, dst])
            .expect("relative copy");
        assert!(rel.join("copy.txt").exists());

        let src = s(&mut rt, "rel/copy.txt");
        let dst = s(&mut rt, "rel/moved.txt");
        rt.call_builtin("ПереместитьФайл", &[src, dst])
            .expect("relative move");
        assert!(!rel.join("copy.txt").exists());
        assert_eq!(fs::read(rel.join("moved.txt")).unwrap(), b"a");

        let rel_dir = s(&mut rt, "rel");
        let mask = s(&mut rt, "*.txt");
        rt.call_builtin("УдалитьФайлы", &[rel_dir, mask])
            .expect("relative delete mask");
        assert!(!rel.join("a.txt").exists());
        assert!(!rel.join("moved.txt").exists());
        assert!(rel.join("plain").exists());
        assert!(rel.join("sub").join("b.txt").exists());

        let rel_dir = s(&mut rt, "rel");
        rt.call_builtin("УдалитьФайлы", &[rel_dir])
            .expect("relative delete directory");
        assert!(!rel.exists());
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn environment_variable_and_binary_string_conversions_work() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    // Global property prerequisites for http.os.
    let background_jobs = rt
        .global_property("ФоновыеЗадания")
        .expect("ФоновыеЗадания global property");
    assert_ne!(background_jobs.tag(), ValueTag::Undefined);
    let bom_enum = rt
        .global_property("ИспользованиеByteOrderMark")
        .expect("ИспользованиеByteOrderMark global property");
    assert_eq!(type_name(&rt.heap, bom_enum), "ИспользованиеByteOrderMark");
    let encoding_enum = rt
        .global_property("КодировкаТекста")
        .expect("КодировкаТекста global property");
    let utf8 = member(&mut rt, encoding_enum, "UTF8");

    // Environment variables.
    let env_name = "BSLCO_TASK7_ENV_TEST_VAR";
    std::env::set_var(env_name, "значение-среды");
    let name_utf8 = s(&mut rt, env_name);
    let value = rt
        .call_builtin("ПолучитьПеременнуюСреды", &[name_utf8])
        .expect("ПолучитьПеременнуюСреды present");
    assert_eq!(type_name(&rt.heap, value), "Строка");
    assert_eq!(text_of(&rt, value), "значение-среды");
    std::env::remove_var(env_name);
    let name_utf8 = s(&mut rt, env_name);
    let value = rt
        .call_builtin("ПолучитьПеременнуюСреды", &[name_utf8])
        .expect("ПолучитьПеременнуюСреды absent");
    assert_eq!(value.tag(), ValueTag::Undefined);
    assert!(rt.call_builtin("ПолучитьПеременнуюСреды", &[]).is_err());

    // String -> BinaryData and back.
    let text = s(&mut rt, "123");
    let data = rt
        .call_builtin("ПолучитьДвоичныеДанныеИзСтроки", &[text])
        .expect("binary default");
    assert_eq!(type_name(&rt.heap, data), "ДвоичныеДанные");
    assert_eq!(binary_bytes(&rt, data), b"123");

    let text = s(&mut rt, "123");
    let data = rt
        .call_builtin(
            "ПолучитьДвоичныеДанныеИзСтроки",
            &[text, utf8, Value::bool(false)],
        )
        .expect("binary utf8 false");
    assert_eq!(binary_bytes(&rt, data), b"123");

    let text = s(&mut rt, "123");
    let utf8 = member(&mut rt, encoding_enum, "UTF8");
    let data = rt
        .call_builtin(
            "ПолучитьДвоичныеДанныеИзСтроки",
            &[text, utf8, Value::bool(true)],
        )
        .expect("binary utf8 true bool");
    let mut expected_bom = vec![0xEF, 0xBB, 0xBF];
    expected_bom.extend_from_slice(b"123");
    assert_eq!(binary_bytes(&rt, data), expected_bom);

    let text = s(&mut rt, "123");
    let utf8 = member(&mut rt, encoding_enum, "UTF8");
    let use_bom = member(&mut rt, bom_enum, "Использовать");
    let no_bom = member(&mut rt, bom_enum, "НеИспользовать");
    let data = rt
        .call_builtin("ПолучитьДвоичныеДанныеИзСтроки", &[text, utf8, no_bom])
        .expect("binary utf8 enum no bom");
    assert_eq!(binary_bytes(&rt, data), b"123");

    let text = s(&mut rt, "123");
    let utf8 = member(&mut rt, encoding_enum, "UTF8");
    let data = rt
        .call_builtin("ПолучитьДвоичныеДанныеИзСтроки", &[text, utf8, use_bom])
        .expect("binary utf8 enum use bom");
    assert_eq!(binary_bytes(&rt, data), expected_bom);

    let text = s(&mut rt, "123");
    let utf8_no_bom = member(&mut rt, encoding_enum, "UTF8NoBOM");
    let data = rt
        .call_builtin(
            "ПолучитьДвоичныеДанныеИзСтроки",
            &[text, utf8_no_bom, use_bom],
        )
        .expect("binary utf8nobom with bom flag");
    assert_eq!(binary_bytes(&rt, data), b"123");

    let text = s(&mut rt, "Привет");
    let ansi = member(&mut rt, encoding_enum, "ANSI");
    let data = rt
        .call_builtin(
            "ПолучитьДвоичныеДанныеИзСтроки",
            &[text, ansi, Value::bool(false)],
        )
        .expect("binary ansi");
    let cp1251 = vec![0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2];
    assert_eq!(binary_bytes(&rt, data), cp1251);

    let ansi = member(&mut rt, encoding_enum, "ANSI");
    let decoded = rt
        .call_builtin("ПолучитьСтрокуИзДвоичныхДанных", &[data, ansi])
        .expect("decode ansi");
    assert_eq!(text_of(&rt, decoded), "Привет");

    let text = s(&mut rt, "123");
    let data = rt
        .call_builtin("ПолучитьДвоичныеДанныеИзСтроки", &[text])
        .expect("binary default roundtrip");
    let decoded = rt
        .call_builtin("ПолучитьСтрокуИзДвоичныхДанных", &[data])
        .expect("decode default");
    assert_eq!(text_of(&rt, decoded), "123");

    let text = s(&mut rt, "123");
    let utf8 = member(&mut rt, encoding_enum, "UTF8");
    let data = rt
        .call_builtin(
            "ПолучитьДвоичныеДанныеИзСтроки",
            &[text, utf8, Value::bool(true)],
        )
        .expect("binary bom");
    let decoded = rt
        .call_builtin("ПолучитьСтрокуИзДвоичныхДанных", &[data])
        .expect("decode bom");
    assert_eq!(text_of(&rt, decoded), "123");

    // Direct read of BOM bytes via BinaryData built from raw bytes is covered
    // through the same decode path using a temp file.
    let dir = temp_dir("binary_decode");
    let bom_file = dir.join("bom.bin");
    fs::write(&bom_file, &expected_bom).unwrap();
    let bom_path = s(&mut rt, &bom_file.to_string_lossy());
    let raw = rt.new_object("ДвоичныеДанные", &[bom_path]).unwrap();
    let decoded = rt
        .call_builtin("ПолучитьСтрокуИзДвоичныхДанных", &[raw])
        .expect("decode raw bom");
    assert_eq!(text_of(&rt, decoded), "123");
    let _ = fs::remove_dir_all(&dir);

    // Undefined/Null optional encoding behaves like omitted encoding.
    let text = s(&mut rt, "abc");
    let data = rt
        .call_builtin(
            "ПолучитьДвоичныеДанныеИзСтроки",
            &[text, Value::undefined(), Value::bool(true)],
        )
        .expect("binary undefined encoding");
    assert_eq!(binary_bytes(&rt, data), b"abc");

    assert!(rt
        .call_builtin("ПолучитьДвоичныеДанныеИзСтроки", &[Value::int(1)],)
        .is_err());
    let not_binary = s(&mut rt, "abc");
    assert!(rt
        .call_builtin("ПолучитьСтрокуИзДвоичныхДанных", &[not_binary])
        .is_err());
}

#[test]
fn http_connection_objects_and_local_get_delete_work() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let server = LocalHttpServer::start();

    // Port parsing and constructor overloads.
    let address = s(&mut rt, "http://localhost:8080");
    let connection = rt
        .new_object("HTTPСоединение", &[address])
        .expect("HTTPСоединение URL port");
    assert_eq!(type_name(&rt.heap, connection), "HTTPСоединение");
    assert_eq!(text_of(&rt, connection), "HTTPСоединение");
    assert_eq!(member_int(&mut rt, connection, "Порт"), 8080);

    let address = s(&mut rt, "http://localhost");
    let connection = rt
        .new_object("HTTPСоединение", &[address, Value::int(8080)])
        .expect("HTTPСоединение explicit port");
    assert_eq!(member_int(&mut rt, connection, "Порт"), 8080);

    let address = s(&mut rt, "http://localhost");
    let connection = rt
        .new_object("HTTPСоединение", &[address])
        .expect("HTTPСоединение default port");
    assert_eq!(member_int(&mut rt, connection, "Порт"), 80);

    // Alias spellings resolve through the registry/runtime.
    let address = s(&mut rt, &server.base_url());
    let connection = rt
        .new_object("HttpСоединение", &[address])
        .expect("HttpСоединение alias");
    assert_eq!(member_int(&mut rt, connection, "Порт"), server.port());
    assert_eq!(member_text(&mut rt, connection, "Пользователь"), "");
    assert_eq!(member_text(&mut rt, connection, "Пароль"), "");

    let address = s(&mut rt, &server.base_url());
    let user = s(&mut rt, "user");
    let password = s(&mut rt, "pass");
    let connection = rt
        .new_object(
            "HttpСоединение",
            &[
                address,
                Value::omitted(),
                user,
                password,
                Value::omitted(),
                Value::int(5),
            ],
        )
        .expect("HttpСоединение six args with omissions");
    assert_eq!(member_text(&mut rt, connection, "Пользователь"), "user");
    assert_eq!(member_text(&mut rt, connection, "Пароль"), "pass");
    let new_user = s(&mut rt, "other");
    rt.member_set(connection, "Пользователь", new_user)
        .expect("set Пользователь");
    assert_eq!(member_text(&mut rt, connection, "Пользователь"), "other");
    let new_password = s(&mut rt, "secret");
    rt.member_set(connection, "Пароль", new_password)
        .expect("set Пароль");
    assert_eq!(member_text(&mut rt, connection, "Пароль"), "secret");

    // Request path property.
    let path = s(&mut rt, "/get?p1=v1&p2=v2");
    let request = rt
        .new_object("HTTPЗапрос", &[path])
        .expect("HTTPЗапрос path");
    assert_eq!(type_name(&rt.heap, request), "HTTPЗапрос");
    assert_eq!(text_of(&rt, request), "HTTPЗапрос");
    assert_eq!(
        member_text(&mut rt, request, "АдресРесурса"),
        "/get?p1=v1&p2=v2"
    );
    let new_path = s(&mut rt, "/other");
    rt.member_set(request, "АдресРесурса", new_path)
        .expect("set АдресРесурса");
    assert_eq!(member_text(&mut rt, request, "АдресРесурса"), "/other");

    // GET /get.
    let path = s(&mut rt, "/get?p1=v1&p2=v2");
    let request = rt
        .new_object("HTTPЗапрос", &[path])
        .expect("HTTPЗапрос /get");
    let response = call(&mut rt, connection, "Получить", &[request]);
    assert_eq!(type_name(&rt.heap, response), "HTTPОтвет");
    assert_eq!(text_of(&rt, response), "HTTPОтвет");
    assert_eq!(member_int(&mut rt, response, "КодСостояния"), 200);
    let body = call(&mut rt, response, "ПолучитьТелоКакСтроку", &[]);
    assert_eq!(type_name(&rt.heap, body), "Строка");
    let body_text = text_of(&rt, body);
    assert!(body_text.contains("\"p1\": \"v1\""), "body: {body_text}");
    assert!(body_text.contains("\"p2\": \"v2\""), "body: {body_text}");
    // Body can be read multiple times.
    let body_again = call(&mut rt, response, "ПолучитьТелоКакСтроку", &[]);
    assert_eq!(text_of(&rt, body_again), body_text);
    let body_binary = call(&mut rt, response, "ПолучитьТелоКакДвоичныеДанные", &[]);
    assert_eq!(type_name(&rt.heap, body_binary), "ДвоичныеДанные");
    assert_eq!(binary_bytes(&rt, body_binary), body_text.as_bytes());
    let headers = member(&mut rt, response, "Заголовки");
    assert_eq!(type_name(&rt.heap, headers), "Соответствие");
    let content_type_key = s(&mut rt, "Content-Type");
    let header_value = match rt.index_get(headers, content_type_key) {
        Ok(value) => value,
        Err(_) => {
            let lower_key = s(&mut rt, "content-type");
            rt.index_get(headers, lower_key)
                .expect("response content-type header")
        }
    };
    assert_eq!(text_of(&rt, header_value), "text/plain");

    // GET /image returns exact raw bytes.
    let path = s(&mut rt, "/image");
    let request = rt
        .new_object("HTTPЗапрос", &[path])
        .expect("HTTPЗапрос /image");
    let image_response = call(&mut rt, connection, "Получить", &[request]);
    assert_eq!(member_int(&mut rt, image_response, "КодСостояния"), 200);
    let image_binary = call(
        &mut rt,
        image_response,
        "ПолучитьТелоКакДвоичныеДанные",
        &[],
    );
    assert_eq!(binary_bytes(&rt, image_binary), IMAGE_BYTES);

    // DELETE /image returns 405 and body.
    let path = s(&mut rt, "/image");
    let request = rt
        .new_object("HTTPЗапрос", &[path])
        .expect("HTTPЗапрос delete /image");
    let delete_response = call(&mut rt, connection, "Удалить", &[request]);
    assert_eq!(member_int(&mut rt, delete_response, "КодСостояния"), 405);
    let delete_body = call(&mut rt, delete_response, "ПолучитьТелоКакСтроку", &[]);
    assert!(text_of(&rt, delete_body).contains("Method Not Allowed"));

    let requests = server.requests();
    assert!(
        requests
            .iter()
            .any(|line| line == "GET /get?p1=v1&p2=v2 HTTP/1.1"),
        "requests: {requests:?}"
    );
    assert!(
        requests.iter().any(|line| line == "GET /image HTTP/1.1"),
        "requests: {requests:?}"
    );
    assert!(
        requests.iter().any(|line| line == "DELETE /image HTTP/1.1"),
        "requests: {requests:?}"
    );
}

#[test]
fn http_https_errors_and_timeouts_are_deterministic_bsl_errors() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    // https is parsed but reports a deterministic TLS-unavailable error.
    let address = s(&mut rt, "https://example.invalid");
    let connection = rt
        .new_object("HTTPСоединение", &[address])
        .expect("https connection object");
    let path = s(&mut rt, "/get");
    let request = rt.new_object("HTTPЗапрос", &[path]).expect("request");
    let error = rt
        .call_method(connection, "Получить", &[request])
        .expect_err("https GET must fail");
    let message = error.to_string().to_uppercase();
    assert!(
        message.contains("HTTPS") && message.contains("TLS"),
        "error: {error}"
    );

    // Connection refused is a BSL error.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind temporary");
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let address = s(&mut rt, &format!("http://{addr}"));
    let connection = rt
        .new_object("HTTPСоединение", &[address])
        .expect("connection refused object");
    let path = s(&mut rt, "/get");
    let request = rt.new_object("HTTPЗапрос", &[path]).unwrap();
    assert!(rt.call_method(connection, "Получить", &[request]).is_err());

    // Read timeout from the 6th constructor argument.
    let silent = SilentServer::start();
    let address = s(&mut rt, &silent.base_url());
    let connection = rt
        .new_object(
            "HTTPСоединение",
            &[
                address,
                Value::omitted(),
                Value::omitted(),
                Value::omitted(),
                Value::omitted(),
                Value::int(1),
            ],
        )
        .expect("timeout connection");
    let path = s(&mut rt, "/get");
    let request = rt.new_object("HTTPЗапрос", &[path]).unwrap();
    let started = Instant::now();
    let error = rt
        .call_method(connection, "Получить", &[request])
        .expect_err("silent server must time out");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "timeout took too long: {:?}",
        started.elapsed()
    );
    let message = error.to_string().to_lowercase();
    assert!(message.contains("таймаут"), "error: {error}");
}

#[test]
fn http_url_copy_and_move_file_transfer_semantics() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let server = LocalHttpServer::start();
    let dir = temp_dir("http_transfer");

    // Copy from URL writes exact bytes and replaces an existing destination.
    let copy_dest = dir.join("copy.bin");
    fs::write(&copy_dest, b"stale-content").unwrap();
    let source = s(&mut rt, &format!("{}/image", server.base_url()));
    let dest = s(&mut rt, &copy_dest.to_string_lossy());
    rt.call_builtin("КопироватьФайл", &[source, dest])
        .expect("КопироватьФайл url");
    assert_eq!(fs::read(&copy_dest).unwrap(), IMAGE_BYTES);

    // Copy from a 404 fails and does not create destination.
    let missing_dest = dir.join("missing.bin");
    let source = s(&mut rt, &format!("{}/not-found", server.base_url()));
    let dest = s(&mut rt, &missing_dest.to_string_lossy());
    let error = rt
        .call_builtin("КопироватьФайл", &[source, dest])
        .expect_err("copy 404 must fail");
    assert!(error.to_string().contains("404"), "error: {error}");
    assert!(!missing_dest.exists());

    // Successful URL move: GET writes destination, DELETE succeeds.
    let move_dest = dir.join("moved.bin");
    let source = s(&mut rt, &format!("{}/move-ok", server.base_url()));
    let dest = s(&mut rt, &move_dest.to_string_lossy());
    rt.call_builtin("ПереместитьФайл", &[source, dest])
        .expect("ПереместитьФайл url success");
    assert_eq!(fs::read(&move_dest).unwrap(), b"move-ok-payload");

    // URL move whose DELETE returns 405: destination remains with downloaded
    // bytes, error text contains numeric status 405.
    let failed_dest = dir.join("move-failed.bin");
    let source = s(&mut rt, &format!("{}/move-fail", server.base_url()));
    let dest = s(&mut rt, &failed_dest.to_string_lossy());
    let error = rt
        .call_builtin("ПереместитьФайл", &[source, dest])
        .expect_err("move DELETE 405 must fail");
    assert!(error.to_string().contains("405"), "error: {error}");
    assert_eq!(fs::read(&failed_dest).unwrap(), b"move-fail-payload");

    let requests = server.requests();
    assert!(
        requests.contains(&"GET /image HTTP/1.1".to_string()),
        "{requests:?}"
    );
    assert!(
        requests.contains(&"DELETE /move-ok HTTP/1.1".to_string()),
        "{requests:?}"
    );
    assert!(
        requests.contains(&"DELETE /move-fail HTTP/1.1".to_string()),
        "{requests:?}"
    );

    // HTTPS URL transfers fail deterministically before network access.
    let https_dest = dir.join("https.bin");
    let source = s(&mut rt, "https://example.invalid/image");
    let dest = s(&mut rt, &https_dest.to_string_lossy());
    let error = rt
        .call_builtin("КопироватьФайл", &[source, dest])
        .expect_err("https copy must fail");
    assert!(
        error.to_string().to_uppercase().contains("HTTPS"),
        "error: {error}"
    );

    let _ = fs::remove_dir_all(&dir);
}
