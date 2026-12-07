use std::{path::Path, sync::Arc};
pub const LIMIT: usize = 5;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: Arc<str>,
    pub missing: bool,
}
impl Item {
    pub fn name(&self) -> &str {
        Path::new(&*self.path).file_name().and_then(|n| n.to_str()).unwrap_or(&self.path)
    }
    pub fn folder(&self) -> &str {
        let Some(parent) = Path::new(&*self.path).parent() else {
            return "";
        };
        parent.file_name().or(Some(parent.as_os_str())).and_then(|n| n.to_str()).unwrap_or("")
    }
}
#[derive(Clone, Debug, Default)]
pub struct Shelf {
    items: Vec<Item>,
}
impl Shelf {
    pub fn items(&self) -> &[Item] {
        &self.items
    }
    pub fn add(&mut self, paths: impl IntoIterator<Item = String>) -> bool {
        let mut next: Vec<Item> = Vec::new();
        for path in paths {
            if path.is_empty() || next.iter().any(|i| *i.path == *path) {
                continue;
            }
            next.push(Item { path: Arc::from(path), missing: false });
        }
        if next.is_empty() {
            return false;
        }
        next.truncate(LIMIT);
        let older: Vec<Item> = self.items.drain(..).filter(|i| !next.iter().any(|n| n.path == i.path)).collect();
        next.extend(older);
        next.truncate(LIMIT);
        self.items = next;
        true
    }
    pub fn remove(&mut self, path: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|i| *i.path != *path);
        self.items.len() != before
    }
    pub fn clear(&mut self) {
        self.items.clear();
    }
    pub fn check(&mut self, exists: impl Fn(&str) -> bool) -> bool {
        let mut changed = false;
        for i in &mut self.items {
            let missing = !exists(&i.path);
            changed |= missing != i.missing;
            i.missing = missing;
        }
        changed
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn paths(s: &Shelf) -> Vec<&str> {
        s.items().iter().map(|i| &*i.path).collect()
    }
    #[test]
    fn drops_go_on_top_in_order_and_the_oldest_falls_off() {
        let mut s = Shelf::default();
        assert!(s.add(["a".into(), "b".into()]));
        assert!(s.add(["c".into(), "d".into(), "c".into()]));
        assert_eq!(paths(&s), ["c", "d", "a", "b"]);
        assert!(s.add(["b".into(), "e".into()]));
        assert_eq!(paths(&s), ["b", "e", "c", "d", "a"]);
        assert!(s.add(["f".into()]));
        assert_eq!(paths(&s), ["f", "b", "e", "c", "d"]);
        assert!(s.add((0..8).map(|i| format!("n{i}"))));
        assert_eq!(paths(&s), ["n0", "n1", "n2", "n3", "n4"]);
        assert!(!s.add([String::new()]));
        assert!(s.remove("n2"));
        assert!(!s.remove("n2"));
        assert_eq!(s.items().len(), 4);
        s.clear();
        assert!(s.items().is_empty());
    }
    #[test]
    fn missing_source_is_marked_and_cleared_when_it_returns() {
        let mut s = Shelf::default();
        s.add(["a".into(), "b".into()]);
        assert!(s.check(|p| p != "b"));
        assert!(!s.items()[0].missing && s.items()[1].missing);
        assert!(!s.check(|p| p != "b"));
        assert!(s.check(|_| true));
        assert!(!s.items()[1].missing);
        s.check(|_| false);
        s.add(["a".into()]);
        assert!(!s.items()[0].missing, "re-dropped file is valid again");
    }
    #[test]
    fn name_and_folder_come_from_the_path() {
        let item = |p: &str| Item { path: Arc::from(p), missing: false };
        assert_eq!(item(r"C:\Users\u\Downloads\invoice.pdf").name(), "invoice.pdf");
        assert_eq!(item(r"C:\Users\u\Downloads\invoice.pdf").folder(), "Downloads");
        assert_eq!(item(r"C:\not.txt").folder(), r"C:\");
    }
}
