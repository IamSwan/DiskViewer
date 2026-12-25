//! A scanned folder, and what the screen is told about it.

use serde::Serialize;

/// Entries a folder keeps; the others are only counted and summed.
pub const KEPT: usize = 100;

#[derive(Default)]
pub struct Folder {
    pub items: Vec<Item>,
    pub rest_count: u64,
    pub rest_size: u64,
    /// Folders at or below this one that couldn't be read.
    pub unread: u32,
}

pub struct Item {
    pub name: Box<str>,
    pub size: u64,
    /// `None` for a file.
    pub folder: Option<Box<Folder>>,
}

#[derive(Serialize)]
pub struct Row {
    pub name: String,
    pub size: u64,
    pub folder: bool,
}

#[derive(Serialize)]
pub struct Rest {
    pub count: u64,
    pub size: u64,
}

#[derive(Serialize)]
pub struct View {
    pub items: Vec<Row>,
    pub rest: Option<Rest>,
    pub total: u64,
    pub unread: u32,
    pub missing: u64,
    pub complete: bool,
}

impl Folder {
    /// Adds an entry whose size is final. Past `KEPT`, the smallest is folded into
    /// the rest and its subtree dropped: it can never make the list again.
    pub fn add(&mut self, item: Item) {
        self.items.push(item);
        if self.items.len() > KEPT {
            let smallest = (0..self.items.len())
                .min_by_key(|&i| self.items[i].size)
                .expect("the list is not empty");
            let gone = self.items.swap_remove(smallest);
            self.rest_count += 1;
            self.rest_size += gone.size;
        }
    }

    /// Orders the entries once no more will come.
    pub fn seal(&mut self) {
        self.items
            .sort_unstable_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
        self.items.shrink_to_fit();
    }

    pub fn size(&self) -> u64 {
        self.items
            .iter()
            .fold(self.rest_size, |sum, item| sum.saturating_add(item.size))
    }

    pub fn find(&self, path: &[String]) -> Option<&Folder> {
        path.iter().try_fold(self, |folder, name| {
            folder
                .items
                .iter()
                .find(|item| *item.name == **name)?
                .folder
                .as_deref()
        })
    }

    pub fn view(&self) -> View {
        let rows = self
            .items
            .iter()
            .map(|item| (&*item.name, item.size, item.folder.is_some()));
        view(
            rows.collect(),
            self.rest_count,
            self.rest_size,
            self.unread,
            true,
        )
    }
}

/// The `KEPT` largest rows, with the others added to the rest.
pub fn view(
    mut rows: Vec<(&str, u64, bool)>,
    mut rest_count: u64,
    mut rest_size: u64,
    unread: u32,
    complete: bool,
) -> View {
    let order = |a: &(&str, u64, bool), b: &(&str, u64, bool)| b.1.cmp(&a.1).then(a.0.cmp(b.0));
    let total = rows
        .iter()
        .fold(rest_size, |sum, row| sum.saturating_add(row.1));
    if rows.len() > KEPT {
        rows.select_nth_unstable_by(KEPT, order);
        rest_count += (rows.len() - KEPT) as u64;
        rest_size += rows.drain(KEPT..).map(|row| row.1).sum::<u64>();
    }
    rows.sort_unstable_by(order);
    View {
        items: rows
            .into_iter()
            .map(|(name, size, folder)| Row {
                name: name.to_owned(),
                size,
                folder,
            })
            .collect(),
        rest: (rest_count > 0).then_some(Rest {
            count: rest_count,
            size: rest_size,
        }),
        total,
        unread,
        missing: 0,
        complete,
    }
}
