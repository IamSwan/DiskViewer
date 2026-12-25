//! Walks a directory tree with a few workers, answering queries while it grows.

use std::collections::HashSet;
use std::io;
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

use crate::listing;
use crate::tree::{self, Folder, Item, View};

/// Workers where seeks cost time, or may: more would mostly add seeks.
const SEEKING_WORKERS: usize = 4;
/// Most workers on solid state. Measured on 32 threads and NVMe, warm cache: C:
/// took 23 s with 4, 13 s with 8 and 11 s with 16; 24 and 32 were no faster.
/// Held to 4 or 8 processors, more workers than processors gained nothing.
const MOST_WORKERS: usize = 16;
const ROOT: usize = 0;

/// How many directories of the volume at `root` to list at once.
pub fn workers(root: &Path) -> usize {
    if !listing::seeks_freely(root) {
        return SEEKING_WORKERS;
    }
    let threads = thread::available_parallelism().map_or(SEEKING_WORKERS, NonZero::get);
    threads.clamp(SEEKING_WORKERS, MOST_WORKERS)
}

/// A folder that is still being scanned.
struct Node {
    name: Box<str>,
    parent: usize,
    /// Subfolders still being scanned.
    open: HashSet<usize>,
    /// Entries whose sizes are final.
    done: Folder,
    /// Everything found at or below this folder so far.
    size: u64,
    unread: u32,
}

#[derive(Default)]
struct State {
    nodes: Vec<Option<Node>>,
    free: Vec<usize>,
    /// Folders to list, newest first so that subtrees finish (and shrink) early.
    queue: Vec<(usize, PathBuf)>,
    /// Set when the walk is over.
    result: Option<Arc<Folder>>,
}

pub struct Scan {
    root: PathBuf,
    state: Mutex<State>,
    work: Condvar,
    /// File ids already counted, when hard links can be told apart.
    seen: Option<Mutex<HashSet<u64>>>,
    /// The disk stopped answering: what is left is not worth listing.
    lost: AtomicBool,
}

/// What one directory holds: its files, already cut to the largest, and its subfolders.
#[derive(Default)]
struct Listed {
    files: Folder,
    folders: Vec<(Box<str>, PathBuf)>,
}

fn device_gone(error: &io::Error) -> bool {
    // NOT_READY, DEV_NOT_EXIST, NO_SUCH_DEVICE, FILE_INVALID (volume dismounted),
    // MEDIA_CHANGED, NO_MEDIA_IN_DRIVE, DEVICE_NOT_CONNECTED
    matches!(
        error.raw_os_error(),
        Some(21 | 55 | 433 | 1006 | 1110 | 1112 | 1167)
    )
}

impl Scan {
    /// `root` must be a `\\?\` path, so that long paths below it work.
    pub fn new(root: PathBuf, unique_ids: bool) -> Self {
        let state = State {
            nodes: vec![Some(Node::new("".into(), ROOT))],
            queue: vec![(ROOT, root.clone())],
            ..State::default()
        };
        Scan {
            root,
            state: Mutex::new(state),
            work: Condvar::new(),
            seen: unique_ids.then(Mutex::default),
            lost: AtomicBool::new(false),
        }
    }

    /// Blocks until the walk is over. Call once.
    pub fn run(&self) -> Arc<Folder> {
        // Asked here and not in `new`: a sleeping disk can be slow to answer.
        self.run_with(workers(&self.root))
    }

    fn run_with(&self, workers: usize) -> Arc<Folder> {
        thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| self.work());
            }
        });
        let state = self.state.lock().unwrap();
        state
            .result
            .clone()
            .expect("the workers stop when it is set")
    }

    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    fn work(&self) {
        // Normal priority on purpose: below normal, a fully busy processor starved
        // the workers while they held the lock, and `view` waited seconds for it.
        let mut buffer = listing::buffer();
        let mut state = self.state.lock().unwrap();
        while state.result.is_none() {
            let Some((node, path)) = state.queue.pop() else {
                state = self.work.wait(state).unwrap();
                continue;
            };
            drop(state);
            let listed = self.list(path, &mut buffer);
            state = self.state.lock().unwrap();
            state.add(node, listed);
            // Wakes workers for the new folders, or to leave when the walk is over.
            self.work.notify_all();
        }
    }

    fn list(&self, path: PathBuf, buffer: &mut [u64]) -> Listed {
        let mut listed = Listed::default();
        if self.lost() {
            listed.files.unread = 1;
            return listed;
        }
        let mut files = Vec::new();
        let result = listing::list(&path, buffer, |entry| {
            if entry.folder {
                let name = entry.name.to_string_lossy().into();
                listed.folders.push((name, path.join(&entry.name)));
            } else {
                files.push(entry);
            }
        });
        if let Err(error) = result {
            listed.files.unread = 1;
            if device_gone(&error) {
                self.lost.store(true, Ordering::Relaxed);
            }
        }
        let mut seen = self.seen.as_ref().map(|seen| seen.lock().unwrap());
        for file in &mut files {
            // Empty files can't change a total, so their ids are not worth keeping.
            // All ones is ReFS's "no 64-bit id".
            if let Some(seen) = &mut seen
                && file.size > 0
                && file.id != u64::MAX
                && !seen.insert(file.id)
            {
                file.size = 0;
            }
        }
        drop(seen);
        for file in files {
            listed.files.add(Item {
                name: file.name.to_string_lossy().into(),
                size: file.size,
                folder: None,
            });
        }
        listed
    }

    /// The folder at `path` as known now; `None` if there is no such folder.
    pub fn view(&self, path: &[String]) -> Option<View> {
        let state = self.state.lock().unwrap();
        if let Some(result) = state.result.clone() {
            drop(state);
            return Some(result.find(path)?.view());
        }
        let mut node = state.node(ROOT);
        for (depth, name) in path.iter().enumerate() {
            let open = node.open.iter().find(|&&i| *state.node(i).name == **name);
            match open {
                Some(&child) => node = state.node(child),
                // Not being scanned: either finished or unknown.
                None => return Some(node.done.find(&path[depth..])?.view()),
            }
        }
        let done = node
            .done
            .items
            .iter()
            .map(|item| (&*item.name, item.size, item.folder.is_some()));
        let open = node.open.iter().map(|&i| {
            let child = state.node(i);
            (&*child.name, child.size, true)
        });
        Some(tree::view(
            done.chain(open).collect(),
            node.done.rest_count,
            node.done.rest_size,
            node.unread,
            false,
        ))
    }
}

impl Node {
    fn new(name: Box<str>, parent: usize) -> Self {
        Node {
            name,
            parent,
            open: HashSet::new(),
            done: Folder::default(),
            size: 0,
            unread: 0,
        }
    }
}

impl State {
    fn node(&self, i: usize) -> &Node {
        self.nodes[i].as_ref().expect("a live node")
    }

    fn node_mut(&mut self, i: usize) -> &mut Node {
        self.nodes[i].as_mut().expect("a live node")
    }

    fn add(&mut self, node: usize, listed: Listed) {
        let (size, unread) = (listed.files.size(), listed.files.unread);
        self.node_mut(node).done = listed.files;
        let mut above = node;
        loop {
            let current = self.node_mut(above);
            current.size += size;
            current.unread += unread;
            if above == ROOT {
                break;
            }
            above = current.parent;
        }
        for (name, path) in listed.folders {
            let child = Node::new(name, node);
            let i = match self.free.pop() {
                Some(i) => {
                    self.nodes[i] = Some(child);
                    i
                }
                None => {
                    self.nodes.push(Some(child));
                    self.nodes.len() - 1
                }
            };
            self.node_mut(node).open.insert(i);
            self.queue.push((i, path));
        }
        self.finish(node);
    }

    /// Seals `node` if nothing below it is left to scan, then its parents likewise.
    /// `node` has just been listed, or lost its last open subfolder.
    fn finish(&mut self, mut node: usize) {
        while self.node(node).open.is_empty() {
            let mut finished = self.nodes[node].take().expect("a live node");
            finished.done.unread = finished.unread;
            finished.done.seal();
            if node == ROOT {
                self.result = Some(Arc::new(finished.done));
                return;
            }
            self.free.push(node);
            let parent = self.node_mut(finished.parent);
            parent.open.remove(&node);
            parent.done.add(Item {
                name: finished.name,
                size: finished.size,
                folder: Some(Box::new(finished.done)),
            });
            node = finished.parent;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    const BLOCK: u64 = 64 * 1024;

    fn scan(dir: &TestDir) -> Arc<Folder> {
        Scan::new(dir.path().to_owned(), true).run()
    }

    fn rows(view: &View) -> Vec<(&str, u64, bool)> {
        view.items
            .iter()
            .map(|r| (r.name.as_str(), r.size, r.folder))
            .collect()
    }

    fn path(names: &[&str]) -> Vec<String> {
        names.iter().map(|&n| n.to_owned()).collect()
    }

    #[test]
    fn sizes_roll_up_and_are_sorted() {
        let dir = TestDir::new();
        dir.file("small.bin", BLOCK);
        dir.file("a/mid.bin", 3 * BLOCK);
        dir.file("b/c/big.bin", 5 * BLOCK);
        dir.file("b/other.bin", BLOCK);
        dir.folder("empty");

        let root = scan(&dir);

        assert_eq!(
            rows(&root.view()),
            [
                ("b", 6 * BLOCK, true),
                ("a", 3 * BLOCK, true),
                ("small.bin", BLOCK, false),
                ("empty", 0, true),
            ]
        );
        assert_eq!(root.size(), 10 * BLOCK);
        assert_eq!(root.unread, 0);
        let c = root.find(&path(&["b", "c"])).unwrap().view();
        assert_eq!(rows(&c), [("big.bin", 5 * BLOCK, false)]);
        assert!(root.find(&path(&["small.bin"])).is_none());
        assert!(root.find(&path(&["nope"])).is_none());
    }

    #[test]
    fn hard_link_is_counted_once() {
        let dir = TestDir::new();
        dir.file("one/data.bin", 4 * BLOCK);
        dir.folder("two");
        std::fs::hard_link(
            dir.path().join("one/data.bin"),
            dir.path().join("two/link.bin"),
        )
        .unwrap();

        assert_eq!(scan(&dir).size(), 4 * BLOCK);
        // Without reliable ids (FAT), nothing is deduplicated.
        let twice = Scan::new(dir.path().to_owned(), false).run();
        assert_eq!(twice.size(), 8 * BLOCK);
    }

    #[test]
    fn junction_is_not_followed() {
        let dir = TestDir::new();
        dir.file("real/data.bin", 2 * BLOCK);
        dir.junction("link", "real");

        let root = scan(&dir);

        assert_eq!(rows(&root.view()), [("real", 2 * BLOCK, true)]);
        assert_eq!(root.unread, 0);
    }

    #[test]
    fn denied_folder_is_counted_as_unread() {
        let dir = TestDir::new();
        dir.file("locked/secret.bin", 2 * BLOCK);
        dir.file("open/data.bin", 3 * BLOCK);
        dir.file("beside.bin", BLOCK);
        let _denied = dir.deny_listing("locked");

        let root = scan(&dir);

        assert_eq!(root.unread, 1);
        assert_eq!(root.size(), 4 * BLOCK);
        assert_eq!(root.find(&path(&["locked"])).unwrap().unread, 1);
        assert_eq!(root.find(&path(&["open"])).unwrap().unread, 0);
    }

    #[test]
    fn past_100_entries_the_rest_is_grouped() {
        let dir = TestDir::new();
        for i in 0..90 {
            dir.file(&format!("big{i:03}"), 2 * BLOCK);
        }
        // Folders compete with files for the same 100 places.
        for i in 0..15 {
            dir.file(&format!("folder{i:02}/data"), 3 * BLOCK);
        }
        for i in 0..25 {
            dir.file(&format!("small{i:02}"), BLOCK);
        }

        let view = scan(&dir).view();

        assert_eq!(view.items.len(), 100);
        assert_eq!(view.items.iter().filter(|r| r.folder).count(), 15);
        let rest = view.rest.unwrap();
        // 5 of the 90 and all 25 small ones.
        assert_eq!((rest.count, rest.size), (30, 5 * 2 * BLOCK + 25 * BLOCK));
        assert_eq!(view.total, (90 * 2 + 15 * 3 + 25) * BLOCK);
    }

    #[test]
    fn live_view_shows_sizes_so_far() {
        let scan = Scan::new(PathBuf::from(r"\\?\C:\unused"), true);
        let file = |name: &str, size| Item {
            name: name.into(),
            size,
            folder: None,
        };
        let mut top = Listed::default();
        top.files.add(file("f", 10));
        top.folders.push(("sub".into(), PathBuf::new()));
        scan.state.lock().unwrap().add(ROOT, top);

        let mut sub = Listed::default();
        sub.files.add(file("g", 30));
        sub.folders.push(("deeper".into(), PathBuf::new()));
        let child = scan.state.lock().unwrap().queue.pop().unwrap().0;
        scan.state.lock().unwrap().add(child, sub);

        let view = scan.view(&[]).unwrap();
        assert_eq!(rows(&view), [("sub", 30, true), ("f", 10, false)]);
        assert!(!view.complete);
        let deeper = scan.view(&path(&["sub", "deeper"])).unwrap();
        assert!(deeper.items.is_empty() && !deeper.complete);
        assert!(scan.view(&path(&["nope"])).is_none());

        let last = scan.state.lock().unwrap().queue.pop().unwrap().0;
        scan.state.lock().unwrap().add(last, Listed::default());
        let view = scan.view(&[]).unwrap();
        assert!(view.complete);
        assert_eq!(view.total, 40);
    }

    /// What `dir` holds, walked one entry at a time.
    fn walk(dir: &Path) -> u64 {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                match entry.file_type().unwrap().is_dir() {
                    true => walk(&entry.path()),
                    false => entry.metadata().unwrap().len(),
                }
            })
            .sum()
    }

    fn assert_matches(folder: &Folder, dir: &Path) {
        assert_eq!(folder.size(), walk(dir), "{}", dir.display());
        for item in &folder.items {
            if let Some(sub) = &item.folder {
                assert_matches(sub, &dir.join(&*item.name));
            }
        }
    }

    #[test]
    fn many_workers_agree_with_a_plain_walk() {
        let dir = TestDir::new();
        // 3,000 folders, few of them with data, to keep the test quick.
        for i in 0..3000 {
            let folder = format!("{}/{}/{}", i / 300, i / 15 % 20, i % 15);
            match i % 10 {
                0 => dir.file(&format!("{folder}/data"), BLOCK),
                _ => dir.folder(&folder),
            }
        }

        let root = Scan::new(dir.path().to_owned(), true).run_with(32);

        assert_eq!(root.size(), 300 * BLOCK);
        assert_eq!(root.unread, 0);
        assert_matches(&root, dir.path());
    }

    #[test]
    fn a_path_that_is_no_volume_gets_few_workers() {
        let dir = TestDir::new();
        assert_eq!(workers(dir.path()), SEEKING_WORKERS);
    }

    #[test]
    fn missing_root_is_unread_not_a_hang() {
        let dir = TestDir::new();
        let root = Scan::new(dir.path().join("gone"), true).run();
        assert_eq!((root.items.len(), root.unread), (0, 1));
    }
}
