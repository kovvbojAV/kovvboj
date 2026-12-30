//! Your own order on the library, beyond favourites: folders you make and put
//! things in, and tags you give them. Both key on the same ids favourites do
//! (`SourceEntry::id`), and live beside them, global to the rig.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct LibraryMeta {
    /// Folder name → what is in it, in the order it went in.
    pub folders: BTreeMap<String, Vec<String>>,
    /// Id → its tags.
    pub tags: BTreeMap<String, BTreeSet<String>>,
}

impl LibraryMeta {
    /// A missing file means no folders or tags yet. One that won't parse is
    /// moved aside to `<name>.bak` rather than read as empty, which the next
    /// save would write over.
    pub fn load(path: &Path) -> Self {
        let Ok(json) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&json).unwrap_or_else(|e| {
            let bak = path.with_extension("json.bak");
            log::warn!(
                "[Library] {} unreadable ({e}); kept as {}",
                path.display(),
                bak.display()
            );
            let _ = std::fs::rename(path, bak);
            Self::default()
        })
    }

    /// Written whole to a temporary file and renamed over, so a crash
    /// mid-write leaves the old file rather than half of the new one.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    /// Put `id` in `folder`, making the folder if it is new; or take it out.
    /// A blank name does nothing.
    pub fn toggle_in_folder(&mut self, folder: &str, id: &str) {
        let folder = folder.trim();
        if folder.is_empty() {
            return;
        }
        let items = self.folders.entry(folder.to_string()).or_default();
        match items.iter().position(|i| i == id) {
            Some(i) => {
                items.remove(i);
            }
            None => items.push(id.to_string()),
        }
    }

    /// Rename a folder, keeping its contents. Refused (false) onto a blank
    /// name or one already taken, which would merge two folders unasked.
    pub fn rename_folder(&mut self, from: &str, to: &str) -> bool {
        let to = to.trim();
        if to.is_empty() || self.folders.contains_key(to) {
            return false;
        }
        match self.folders.remove(from) {
            Some(items) => {
                self.folders.insert(to.to_string(), items);
                true
            }
            None => false,
        }
    }

    /// Tags are trimmed and lower-cased, so "Glitch" and "glitch " are one
    /// tag. A blank one does nothing.
    pub fn add_tag(&mut self, id: &str, tag: &str) {
        let tag = tag.trim().to_lowercase();
        if !tag.is_empty() {
            self.tags.entry(id.to_string()).or_default().insert(tag);
        }
    }

    pub fn remove_tag(&mut self, id: &str, tag: &str) {
        if let Some(tags) = self.tags.get_mut(id) {
            tags.remove(tag);
            if tags.is_empty() {
                self.tags.remove(id);
            }
        }
    }

    pub fn has_tag(&self, id: &str, tag: &str) -> bool {
        self.tags.get(id).is_some_and(|t| t.contains(tag))
    }

    /// Every tag in use, sorted: the filter chips.
    pub fn all_tags(&self) -> BTreeSet<&str> {
        self.tags.values().flatten().map(String::as_str).collect()
    }

    /// Whether search text matches one of `id`'s tags.
    pub fn tag_matches(&self, id: &str, query: &str) -> bool {
        self.tags
            .get(id)
            .is_some_and(|t| t.iter().any(|tag| tag.contains(query)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_and_tags_round_trip_and_tidy_their_input() {
        let mut m = LibraryMeta::default();
        m.toggle_in_folder(" Set 1 ", "riso");
        m.toggle_in_folder("Set 1", "contour");
        m.toggle_in_folder("", "riso");
        m.add_tag("riso", " Print ");
        m.add_tag("riso", "print");
        m.add_tag("riso", "  ");
        assert_eq!(m.folders["Set 1"], ["riso", "contour"]);
        assert_eq!(m.folders.len(), 1, "a blank folder name made a folder");
        assert_eq!(m.all_tags().into_iter().collect::<Vec<_>>(), ["print"]);

        let dir = std::env::temp_dir().join(format!("kovvboj-libmeta-{}", std::process::id()));
        let path = dir.join("library.json");
        m.save(&path).unwrap();
        assert_eq!(LibraryMeta::load(&path), m);

        m.toggle_in_folder("Set 1", "riso");
        m.remove_tag("riso", "print");
        assert_eq!(m.folders["Set 1"], ["contour"]);
        assert!(m.tags.is_empty(), "an untagged id keeps an empty entry");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_rename_never_merges_two_folders() {
        let mut m = LibraryMeta::default();
        m.toggle_in_folder("a", "x");
        m.toggle_in_folder("b", "y");
        assert!(!m.rename_folder("a", "b"));
        assert!(!m.rename_folder("a", " "));
        assert!(m.rename_folder("a", "c"));
        assert_eq!(m.folders.keys().collect::<Vec<_>>(), ["b", "c"]);
        assert_eq!(m.folders["c"], ["x"]);
    }

    /// A file this build can't read must still be there afterwards: loading
    /// it as empty and then saving would wipe every folder and tag.
    #[test]
    fn an_unreadable_file_is_kept_aside_not_written_over() {
        let dir = std::env::temp_dir().join(format!("kovvboj-libmeta-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("library.json");
        std::fs::write(&path, "{\"folders\": [1, 2]}").unwrap();
        assert_eq!(LibraryMeta::load(&path), LibraryMeta::default());
        assert_eq!(
            std::fs::read_to_string(dir.join("library.json.bak")).unwrap(),
            "{\"folders\": [1, 2]}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
