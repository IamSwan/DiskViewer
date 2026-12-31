//! What the window shows and how it gets there. One worker thread does all that can
//! wait for a disk, so that no call on `Screen` ever does.

use std::os::windows::process::CommandExt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::engine::{Disk, Engine};
use crate::tree::View;
use crate::{data_dir, disks};

/// How long after a load the next one starts, while something is changing.
const POLL: Duration = Duration::from_millis(500);
const UNREADABLE: &str = "The disks couldn’t be read.";

#[derive(Clone, Default)]
struct Place {
    disk: Option<String>,
    path: Vec<String>,
}

#[derive(Deserialize)]
struct Wish {
    disk: String,
    path: Vec<String>,
}

/// What was asked for and the worker hasn't taken yet.
#[derive(Default)]
struct Inbox {
    wish: Option<Place>,
    scan: Option<String>,
    explore: Option<Place>,
    poke: bool,
    closed: bool,
}

impl Inbox {
    fn idle(&self) -> bool {
        self.wish.is_none()
            && self.scan.is_none()
            && self.explore.is_none()
            && !self.poke
            && !self.closed
    }
}

#[derive(Clone, Serialize)]
struct Notice {
    id: u64,
    text: String,
}

#[derive(Default, Serialize)]
struct State {
    ready: bool,
    disks: Vec<Disk>,
    disk: Option<String>,
    path: Vec<String>,
    folder: Option<View>,
    problem: Option<&'static str>,
    notice: Option<Notice>,
}

impl State {
    fn failed(problem: &'static str) -> State {
        State {
            ready: true,
            problem: Some(problem),
            ..State::default()
        }
    }

    fn place(&self) -> Place {
        Place {
            disk: self.disk.clone(),
            path: self.path.clone(),
        }
    }

    /// Whether another load would soon find something else.
    fn growing(&self) -> bool {
        let shown = |disk: &Disk| Some(&disk.id) == self.disk.as_ref() && disk.connected;
        self.disks.iter().any(|disk| disk.scanning)
            || self.folder.as_ref().is_some_and(|folder| !folder.complete)
                && self.disks.iter().any(shown)
    }
}

#[derive(Default)]
struct Published {
    /// The state without its version, to tell whether anything changed.
    body: Vec<u8>,
    json: Arc<[u8]>,
    /// Where `json` is.
    place: Place,
}

#[derive(Default)]
struct Shared {
    inbox: Mutex<Inbox>,
    wake: Condvar,
    published: Mutex<Published>,
    version: AtomicU64,
}

/// A panic elsewhere must not take the window's state with it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `None` if `work` panicked.
pub(crate) fn catch<T>(work: impl FnOnce() -> T) -> Option<T> {
    panic::catch_unwind(AssertUnwindSafe(work)).ok()
}

impl Shared {
    fn publish(&self, state: &State) {
        let body = serde_json::to_vec(state).expect("the state is plain data");
        let mut published = lock(&self.published);
        published.place = state.place();
        if published.body == body {
            return;
        }
        let version = self.version.load(Ordering::Relaxed) + 1;
        let mut json = format!("{{\"version\":{version},").into_bytes();
        json.extend_from_slice(&body[1..]);
        published.json = json.into();
        published.body = body;
        // Stored under the lock: who sees this version can read its state.
        self.version.store(version, Ordering::Release);
    }
}

pub struct Screen {
    shared: Arc<Shared>,
}

impl Screen {
    pub fn open() -> Screen {
        disks::suppress_error_dialogs();
        match data_dir() {
            Some(dir) => Screen::start(Arc::new(Engine::new(dir))),
            None => Screen::failed("LOCALAPPDATA is not set."),
        }
    }

    fn start(engine: Arc<Engine>) -> Screen {
        let screen = Screen::idle();
        let worker = Worker::new(&screen, engine);
        match thread::Builder::new().spawn(move || worker.run()) {
            Ok(_) => screen,
            Err(_) => Screen::failed(UNREADABLE),
        }
    }

    /// A screen with nothing on it and no worker yet.
    fn idle() -> Screen {
        let screen = Screen {
            shared: Arc::default(),
        };
        screen.shared.publish(&State::default());
        screen
    }

    /// A screen that only ever says what went wrong.
    pub(crate) fn failed(problem: &'static str) -> Screen {
        let screen = Screen::idle();
        screen.shared.publish(&State::failed(problem));
        screen
    }

    /// Where the user wants to be, as `{"disk": id, "path": [names]}`. Anything
    /// else is ignored.
    pub fn go(&self, json: &[u8]) {
        if let Ok(Wish { disk, path }) = serde_json::from_slice(json) {
            let disk = Some(disk);
            self.ask(|inbox| inbox.wish = Some(Place { disk, path }));
        }
    }

    /// Scans the disk that is shown again.
    pub fn scan(&self) {
        let shown = lock(&self.shared.published).place.disk.clone();
        if let Some(disk) = shown {
            self.ask(|inbox| inbox.scan = Some(disk));
        }
    }

    /// Opens the folder that is shown in File Explorer.
    pub fn explore(&self) {
        // Taken now: it is what the user is looking at.
        let shown = lock(&self.shared.published).place.clone();
        self.ask(|inbox| inbox.explore = Some(shown));
    }

    /// Loads again now.
    pub fn poke(&self) {
        self.ask(|inbox| inbox.poke = true);
    }

    /// Changes when `state` does.
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Acquire)
    }

    /// The newest state, as JSON.
    pub fn state(&self) -> Arc<[u8]> {
        lock(&self.shared.published).json.clone()
    }

    fn ask(&self, change: impl FnOnce(&mut Inbox)) {
        change(&mut lock(&self.shared.inbox));
        self.shared.wake.notify_one();
    }
}

impl Drop for Screen {
    /// The worker leaves on its own: it may be waiting for a sleeping disk.
    fn drop(&mut self) {
        self.ask(|inbox| inbox.closed = true);
    }
}

struct Worker {
    shared: Arc<Shared>,
    engine: Arc<Engine>,
    wish: Place,
    notice: Option<Notice>,
}

impl Worker {
    fn new(screen: &Screen, engine: Arc<Engine>) -> Worker {
        Worker {
            shared: screen.shared.clone(),
            engine,
            wish: Place::default(),
            notice: None,
        }
    }

    fn run(mut self) {
        // The disks first, so that the connected ones start scanning at once.
        catch(|| {
            self.engine.list_disks();
            self.engine.load_snapshots();
        });
        loop {
            let growing = self.turn();
            let inbox = lock(&self.shared.inbox);
            let idle = |inbox: &mut Inbox| inbox.idle();
            let inbox = if growing {
                let woken = self.shared.wake.wait_timeout_while(inbox, POLL, idle);
                woken.unwrap_or_else(PoisonError::into_inner).0
            } else {
                let woken = self.shared.wake.wait_while(inbox, idle);
                woken.unwrap_or_else(PoisonError::into_inner)
            };
            if inbox.closed {
                return;
            }
        }
    }

    /// Does what was asked and loads once. True while what it found is still changing.
    fn turn(&mut self) -> bool {
        let (wish, scan, explore) = {
            let mut inbox = lock(&self.shared.inbox);
            inbox.poke = false;
            (inbox.wish.take(), inbox.scan.take(), inbox.explore.take())
        };
        if let Some(disk) = scan {
            catch(|| self.engine.start_scan(&disk));
        }
        if let Some(Place {
            disk: Some(disk),
            path,
        }) = explore
            && let Some(Err(text)) = catch(|| open_in_explorer(&self.engine, &disk, &path))
        {
            let id = self.notice.as_ref().map_or(0, |notice| notice.id) + 1;
            self.notice = Some(Notice { id, text });
        }
        if let Some(wish) = wish {
            self.wish = wish;
        }
        let mut state =
            catch(|| load(&self.engine, &self.wish)).unwrap_or_else(|| State::failed(UNREADABLE));
        // The newest wish wins: what was loaded for an older one is never shown.
        if lock(&self.shared.inbox).wish.is_some() {
            return false;
        }
        self.wish = state.place();
        state.notice = self.notice.clone();
        self.shared.publish(&state);
        state.growing()
    }
}

/// The disks, and the folder wished for or else its nearest parent that is there.
fn load(engine: &Arc<Engine>, wish: &Place) -> State {
    let disks = engine.list_disks();
    let wished = |disk: &&Disk| Some(&disk.id) == wish.disk.as_ref();
    let Some(disk) = disks.iter().find(wished).or_else(|| disks.first()) else {
        return State::failed("No disks found.");
    };
    let id = disk.id.clone();
    let mut path = if wished(&disk) {
        wish.path.clone()
    } else {
        Vec::new()
    };
    let folder = loop {
        match engine.open_folder(&id, &path) {
            Ok(view) => break Some(view),
            Err(_) if path.pop().is_some() => {}
            Err(_) => break None,
        }
    };
    State {
        ready: true,
        disks,
        disk: Some(id),
        path,
        folder,
        ..State::default()
    }
}

/// Shows a scanned folder in File Explorer.
fn open_in_explorer(engine: &Engine, disk: &str, path: &[String]) -> Result<(), String> {
    let folder = engine.locate(disk, path)?;
    // Given a path it can't open, Explorer shows some other folder instead of failing.
    if !folder.is_dir() {
        return Err("This folder is no longer there.".to_owned());
    }
    let windows = std::env::var("SystemRoot").map_err(|e| e.to_string())?;
    // Quoted by hand: Explorer splits an unquoted path at commas.
    std::process::Command::new(format!(r"{windows}\explorer.exe"))
        .raw_arg(format!("\"{}\"", folder.display()))
        .spawn()
        .map(drop)
        .map_err(|e| format!("Explorer could not start: {e}"))
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    use serde_json::{Value, json};

    use super::*;
    use crate::disks::Volume;
    use crate::test_dir::TestDir;

    const BLOCK: u64 = 64 * 1024;

    /// A folder standing in for a disk. No drive is called `?:`, so that Explorer
    /// never opens here.
    fn volume(id: &str) -> Volume {
        Volume {
            id: id.to_owned(),
            name: "Test (?:)".into(),
            letter: '?',
            total: 1000 * BLOCK,
            free: 400 * BLOCK,
            unique_ids: true,
        }
    }

    /// A screen whose worker runs only when a test says so, on the scanned `disk`.
    fn scanned(disk: &TestDir, data: &TestDir) -> (Screen, Worker, String) {
        let id = disk.path().to_str().unwrap().to_owned();
        let found = id.clone();
        let engine = Arc::new(Engine::on_demand(data.path().to_owned(), move || {
            vec![volume(&found)]
        }));
        engine.list_disks();
        engine.start_scan(&id);
        engine.wait(&id, None);
        let screen = Screen::idle();
        let worker = Worker::new(&screen, engine);
        (screen, worker, id)
    }

    fn read(screen: &Screen) -> Value {
        serde_json::from_slice(&screen.state()).unwrap()
    }

    fn go(screen: &Screen, disk: &str, path: &[&str]) {
        screen.go(json!({"disk": disk, "path": path}).to_string().as_bytes());
    }

    #[test]
    fn falls_back_to_the_nearest_parent_that_is_there() {
        let (disk, data) = (TestDir::new(), TestDir::new());
        disk.file("sub/inner/file.bin", BLOCK);
        let (screen, mut worker, id) = scanned(&disk, &data);
        assert_eq!(read(&screen)["ready"], false);

        go(&screen, &id, &["sub", "gone", "deeper"]);
        assert!(!worker.turn());
        let state = read(&screen);
        assert_eq!(state["ready"], true);
        assert_eq!(state["disks"][0]["lastSeen"], Value::Null);
        assert_eq!(
            (&state["disk"], &state["path"]),
            (&json!(id), &json!(["sub"]))
        );
        assert_eq!(state["folder"]["items"][0]["name"], "inner");
        assert_eq!(state["problem"], Value::Null);
        assert_eq!(state["notice"], Value::Null);

        // A disk that isn't there gives the first one, from its top.
        go(&screen, "nope", &["sub"]);
        worker.turn();
        assert_eq!(read(&screen)["path"], json!([]));
    }

    #[test]
    fn newest_wish_wins() {
        let (disk, data) = (TestDir::new(), TestDir::new());
        disk.file("a/file.bin", BLOCK);
        disk.file("b/file.bin", BLOCK);
        let id = disk.path().to_str().unwrap().to_owned();

        let screen = Arc::new(Screen::idle());
        // Asks for `b` while the disks of the first load are being listed.
        let late: Arc<OnceLock<Arc<Screen>>> = Arc::default();
        let (found, asker, asked) = (id.clone(), late.clone(), AtomicBool::new(false));
        let engine = Arc::new(Engine::on_demand(data.path().to_owned(), move || {
            if let Some(screen) = asker.get()
                && !asked.swap(true, Ordering::Relaxed)
            {
                go(screen, &found, &["b"]);
            }
            vec![volume(&found)]
        }));
        engine.list_disks();
        engine.start_scan(&id);
        engine.wait(&id, None);
        let mut worker = Worker::new(&screen, engine);
        assert!(late.set(screen.clone()).is_ok());

        go(&screen, &id, &["gone"]);
        go(&screen, &id, &["a"]);
        worker.turn();
        assert_eq!(screen.version(), 1, "the load of `a` was not to be shown");
        worker.turn();
        assert_eq!(read(&screen)["path"], json!(["b"]));
    }

    #[test]
    fn version_changes_only_with_the_state() {
        let (disk, data) = (TestDir::new(), TestDir::new());
        disk.file("sub/file.bin", BLOCK);
        let (screen, mut worker, id) = scanned(&disk, &data);

        worker.turn();
        let version = screen.version();
        screen.poke();
        worker.turn();
        go(&screen, &id, &[]);
        worker.turn();
        assert_eq!(screen.version(), version);
        go(&screen, &id, &["sub"]);
        worker.turn();
        assert_eq!(screen.version(), version + 1);
        assert_eq!(read(&screen)["version"], version + 1);
    }

    #[test]
    fn each_failure_to_explore_is_a_new_notice() {
        let (disk, data) = (TestDir::new(), TestDir::new());
        let (screen, mut worker, _) = scanned(&disk, &data);
        worker.turn();

        for id in 1..=2 {
            screen.explore();
            worker.turn();
            let text = "This folder is no longer there.";
            assert_eq!(read(&screen)["notice"], json!({"id": id, "text": text}));
        }
    }

    #[test]
    fn bad_wishes_are_ignored() {
        let screen = Screen::idle();
        for json in [
            "",
            "{",
            "[]",
            r#"{"path":[]}"#,
            r#"{"disk":1,"path":[]}"#,
            "\u{ff}",
        ] {
            screen.go(json.as_bytes());
        }
        screen.go(&[0xff, 0xfe]);
        assert!(lock(&screen.shared.inbox).idle());
    }

    #[test]
    fn a_panic_while_loading_becomes_a_problem() {
        let data = TestDir::new();
        let engine = Arc::new(Engine::on_demand(data.path().to_owned(), || {
            panic!("expected by the test")
        }));
        let screen = Screen::idle();

        Worker::new(&screen, engine).turn();

        let state = read(&screen);
        assert_eq!(state["problem"], UNREADABLE);
        assert_eq!(state["disks"], json!([]));
        assert_eq!(state["ready"], true);
    }

    #[test]
    fn says_when_there_is_no_disk() {
        let data = TestDir::new();
        let engine = Arc::new(Engine::on_demand(data.path().to_owned(), Vec::new));
        let screen = Screen::idle();

        Worker::new(&screen, engine).turn();

        assert_eq!(read(&screen)["problem"], "No disks found.");
    }

    #[test]
    fn worker_loads_when_asked_and_leaves_when_closed() {
        let (disk, data) = (TestDir::new(), TestDir::new());
        let id = disk.path().to_str().unwrap().to_owned();
        let engine = Arc::new(Engine::on_demand(data.path().to_owned(), move || {
            vec![volume(&id)]
        }));
        let gone = Arc::downgrade(&engine);
        let until = |done: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !done() {
                assert!(start.elapsed() < Duration::from_secs(60), "still waiting");
                thread::sleep(Duration::from_millis(1));
            }
        };

        let screen = Screen::start(engine);
        until(&|| read(&screen)["ready"] == true);
        screen.scan();
        until(&|| read(&screen)["folder"]["complete"] == true);
        drop(screen);
        until(&|| gone.upgrade().is_none());
    }
}
