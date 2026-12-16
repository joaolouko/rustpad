//! Sound library management: the in-memory collection of sounds and
//! categories plus every operation the user can perform on it.
//!
//! This module is pure logic (no I/O except in [`import`]) so it is fully unit
//! tested. The UI mutates the library exclusively through these methods.

pub mod import;
pub mod worker;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::model::{AudioMeta, Category, CategoryId, Rgb, Sound, SoundId};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum LibraryError {
    #[error("o nome não pode ficar vazio")]
    EmptyName,
    #[error("já existe uma categoria chamada \"{0}\"")]
    DuplicateCategory(String),
    #[error("som não encontrado")]
    SoundNotFound,
    #[error("categoria não encontrada")]
    CategoryNotFound,
}

/// Which subset of the library a grid shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Scope {
    All,
    Uncategorized,
    Category(CategoryId),
}

impl Scope {
    pub fn matches(self, sound: &Sound) -> bool {
        match self {
            Scope::All => true,
            Scope::Uncategorized => sound.category.is_none(),
            Scope::Category(id) => sound.category == Some(id),
        }
    }

    /// Category assigned to sounds imported while this scope is shown.
    pub fn import_category(self) -> Option<CategoryId> {
        match self {
            Scope::Category(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Library {
    /// Global button order. Category grids show the filtered subsequence.
    #[serde(default)]
    pub sounds: Vec<Sound>,
    #[serde(default)]
    pub categories: Vec<Category>,
}

impl Library {
    // ----------------------------------------------------------------- sounds

    pub fn sound(&self, id: SoundId) -> Option<&Sound> {
        self.sounds.iter().find(|s| s.id == id)
    }

    pub fn sound_mut(&mut self, id: SoundId) -> Option<&mut Sound> {
        self.sounds.iter_mut().find(|s| s.id == id)
    }

    fn index_of(&self, id: SoundId) -> Option<usize> {
        self.sounds.iter().position(|s| s.id == id)
    }

    /// `true` if a sound already points at `path` (compared case-insensitively
    /// on Windows, where the file system is case-insensitive).
    pub fn contains_path(&self, path: &Path) -> bool {
        let key = path_key(path);
        self.sounds.iter().any(|s| path_key(&s.path) == key)
    }

    /// Color for the next imported sound: cycles through the palette.
    pub fn next_color(&self) -> Rgb {
        Rgb::palette(self.sounds.len())
    }

    /// Adds a new sound for `path` unless the path is already in the library.
    /// Returns the new id, or `None` for duplicates.
    pub fn import(
        &mut self,
        path: PathBuf,
        meta: Option<AudioMeta>,
        category: Option<CategoryId>,
    ) -> Option<SoundId> {
        if self.contains_path(&path) {
            return None;
        }
        let name = default_name(&path);
        let mut sound = Sound::new(name, path, self.next_color());
        sound.meta = meta;
        sound.category = category.filter(|c| self.category(*c).is_some());
        let id = sound.id;
        self.sounds.push(sound);
        Some(id)
    }

    pub fn remove_sound(&mut self, id: SoundId) -> Option<Sound> {
        let idx = self.index_of(id)?;
        Some(self.sounds.remove(idx))
    }

    pub fn rename_sound(&mut self, id: SoundId, name: &str) -> Result<(), LibraryError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(LibraryError::EmptyName);
        }
        let sound = self.sound_mut(id).ok_or(LibraryError::SoundNotFound)?;
        sound.name = name.to_owned();
        Ok(())
    }

    /// Points a sound at a new file (used when the original was moved/deleted).
    pub fn relocate(
        &mut self,
        id: SoundId,
        path: PathBuf,
        meta: Option<AudioMeta>,
    ) -> Result<(), LibraryError> {
        let sound = self.sound_mut(id).ok_or(LibraryError::SoundNotFound)?;
        sound.path = path;
        sound.meta = meta;
        Ok(())
    }

    pub fn set_sound_category(
        &mut self,
        id: SoundId,
        category: Option<CategoryId>,
    ) -> Result<(), LibraryError> {
        if let Some(c) = category {
            self.category(c).ok_or(LibraryError::CategoryNotFound)?;
        }
        self.sound_mut(id)
            .ok_or(LibraryError::SoundNotFound)?
            .category = category;
        Ok(())
    }

    /// Moves `dragged` so it sits right before `target` in the global order
    /// (or after it when moving forward), which also reorders every
    /// filtered grid consistently.
    pub fn move_sound(&mut self, dragged: SoundId, target: SoundId) {
        if dragged == target {
            return;
        }
        let (Some(from), Some(to)) = (self.index_of(dragged), self.index_of(target)) else {
            return;
        };
        let sound = self.sounds.remove(from);
        // Inserting at the target's original index puts the item after the
        // target when moving forward (indices shifted left by the removal)
        // and before it when moving backward - the natural drag-and-drop feel.
        self.sounds.insert(to.min(self.sounds.len()), sound);
    }

    /// Sounds visible in `scope` that match the search `query`, in button order.
    pub fn view(&self, scope: Scope, query: &str) -> Vec<&Sound> {
        let query = fold(query.trim());
        self.sounds
            .iter()
            .filter(|s| scope.matches(s))
            .filter(|s| query.is_empty() || fold(&s.name).contains(&query))
            .collect()
    }

    pub fn count_in(&self, scope: Scope) -> usize {
        self.sounds.iter().filter(|s| scope.matches(s)).count()
    }

    /// Sound already using `hotkey` (already normalized), excluding `except`.
    pub fn hotkey_owner(&self, hotkey: &str, except: Option<SoundId>) -> Option<&Sound> {
        self.sounds
            .iter()
            .filter(|s| Some(s.id) != except)
            .find(|s| s.hotkey.as_deref() == Some(hotkey))
    }

    // ------------------------------------------------------------- categories

    pub fn category(&self, id: CategoryId) -> Option<&Category> {
        self.categories.iter().find(|c| c.id == id)
    }

    fn check_category_name(
        &self,
        name: &str,
        except: Option<CategoryId>,
    ) -> Result<String, LibraryError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(LibraryError::EmptyName);
        }
        let key = fold(name);
        if self
            .categories
            .iter()
            .any(|c| Some(c.id) != except && fold(&c.name) == key)
        {
            return Err(LibraryError::DuplicateCategory(name.to_owned()));
        }
        Ok(name.to_owned())
    }

    pub fn add_category(&mut self, name: &str) -> Result<CategoryId, LibraryError> {
        let name = self.check_category_name(name, None)?;
        let category = Category::new(name);
        let id = category.id;
        self.categories.push(category);
        Ok(id)
    }

    pub fn rename_category(&mut self, id: CategoryId, name: &str) -> Result<(), LibraryError> {
        let name = self.check_category_name(name, Some(id))?;
        let cat = self
            .categories
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or(LibraryError::CategoryNotFound)?;
        cat.name = name;
        Ok(())
    }

    /// Deletes a category. Its sounds are kept and become uncategorized.
    pub fn remove_category(&mut self, id: CategoryId) -> Result<Category, LibraryError> {
        let idx = self
            .categories
            .iter()
            .position(|c| c.id == id)
            .ok_or(LibraryError::CategoryNotFound)?;
        for s in self.sounds.iter_mut().filter(|s| s.category == Some(id)) {
            s.category = None;
        }
        Ok(self.categories.remove(idx))
    }

    /// Moves a category up (`-1`) or down (`+1`) in the sidebar.
    pub fn shift_category(&mut self, id: CategoryId, delta: isize) {
        let Some(idx) = self.categories.iter().position(|c| c.id == id) else {
            return;
        };
        let new = idx as isize + delta;
        if new >= 0 && (new as usize) < self.categories.len() {
            self.categories.swap(idx, new as usize);
        }
    }
}

/// File stem used as the initial sound name.
pub fn default_name(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().replace(['_'], " ").trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Som sem nome".to_owned())
}

fn path_key(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    if cfg!(windows) { s.to_lowercase() } else { s }
}

/// Case- and accent-insensitive search key ("Reação" matches "reacao").
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib_with(names: &[&str]) -> (Library, Vec<SoundId>) {
        let mut lib = Library::default();
        let ids = names
            .iter()
            .map(|n| {
                lib.import(PathBuf::from(format!("C:/sons/{n}.mp3")), None, None)
                    .unwrap()
            })
            .collect();
        (lib, ids)
    }

    #[test]
    fn import_rejects_duplicate_paths() {
        let mut lib = Library::default();
        assert!(lib.import("C:/a/x.mp3".into(), None, None).is_some());
        assert!(lib.import("C:/a/x.mp3".into(), None, None).is_none());
        assert_eq!(lib.sounds.len(), 1);
        assert_eq!(lib.sounds[0].name, "x");
    }

    #[test]
    fn default_name_replaces_underscores() {
        assert_eq!(default_name(Path::new("/x/air_horn.wav")), "air horn");
    }

    #[test]
    fn rename_validates() {
        let (mut lib, ids) = lib_with(&["a"]);
        assert_eq!(
            lib.rename_sound(ids[0], "   "),
            Err(LibraryError::EmptyName)
        );
        lib.rename_sound(ids[0], "  Novo  ").unwrap();
        assert_eq!(lib.sound(ids[0]).unwrap().name, "Novo");
    }

    #[test]
    fn search_is_case_and_accent_insensitive() {
        let (lib, _) = lib_with(&["Reação Épica", "Buzina", "outro"]);
        let found: Vec<_> = lib
            .view(Scope::All, "reacao")
            .iter()
            .map(|s| s.name.clone())
            .collect();
        assert_eq!(found, vec!["Reação Épica"]);
        assert_eq!(lib.view(Scope::All, "").len(), 3);
    }

    #[test]
    fn categories_filter_and_removal_uncategorizes() {
        let (mut lib, ids) = lib_with(&["a", "b"]);
        let memes = lib.add_category("Memes").unwrap();
        assert_eq!(
            lib.add_category(" memes "),
            Err(LibraryError::DuplicateCategory("memes".into()))
        );
        lib.set_sound_category(ids[0], Some(memes)).unwrap();
        assert_eq!(lib.view(Scope::Category(memes), "").len(), 1);
        assert_eq!(lib.view(Scope::Uncategorized, "").len(), 1);
        lib.remove_category(memes).unwrap();
        assert!(lib.sounds.iter().all(|s| s.category.is_none()));
    }

    #[test]
    fn import_into_unknown_category_is_ignored() {
        let mut lib = Library::default();
        let id = lib
            .import("C:/x.mp3".into(), None, Some(CategoryId::new()))
            .unwrap();
        assert!(lib.sound(id).unwrap().category.is_none());
    }

    #[test]
    fn move_sound_reorders() {
        let (mut lib, ids) = lib_with(&["a", "b", "c", "d"]);
        let names = |lib: &Library| {
            lib.sounds
                .iter()
                .map(|s| s.name.clone())
                .collect::<Vec<_>>()
        };
        lib.move_sound(ids[0], ids[2]); // forward: a lands where c was
        assert_eq!(names(&lib), ["b", "c", "a", "d"]);
        lib.move_sound(ids[3], ids[1]); // backward: d lands before b
        assert_eq!(names(&lib), ["d", "b", "c", "a"]);
    }

    #[test]
    fn hotkey_owner_ignores_self() {
        let (mut lib, ids) = lib_with(&["a", "b"]);
        lib.sound_mut(ids[0]).unwrap().hotkey = Some("F1".into());
        assert_eq!(lib.hotkey_owner("F1", Some(ids[1])).unwrap().id, ids[0]);
        assert!(lib.hotkey_owner("F1", Some(ids[0])).is_none());
    }

    #[test]
    fn shift_category_bounds() {
        let mut lib = Library::default();
        let a = lib.add_category("A").unwrap();
        let b = lib.add_category("B").unwrap();
        lib.shift_category(a, -1);
        assert_eq!(lib.categories[0].id, a);
        lib.shift_category(a, 1);
        assert_eq!(lib.categories[0].id, b);
    }
}
