//! Key-value settings. Values are text; Electron-era builds stored JSON in them, and so does this crate.

use rusqlite::{OptionalExtension, params};

use crate::{Storage, StorageError};

impl Storage {
    pub fn get_value(&self, key: &str) -> Result<Option<String>, StorageError> {
        let conn = self.lock()?;
        conn.query_row("SELECT value FROM kv WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()
        .map_err(StorageError::from)
    }

    pub fn set_value(&self, key: &str, value: &str) -> Result<(), StorageError> {
        self.write("setValue", |conn| {
            conn.execute(
                "INSERT INTO kv (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
            Ok(())
        })
    }

    /// Writes `value` only while the row still holds `expected` (`None`: no row yet). False when another
    /// writer changed it first, so the caller reads again instead of overwriting that change.
    pub fn swap_value(
        &self,
        key: &str,
        expected: Option<&str>,
        value: &str,
    ) -> Result<bool, StorageError> {
        self.write("swapValue", |conn| {
            let changed = match expected {
                Some(old) => conn.execute(
                    "UPDATE kv SET value = ?3 WHERE key = ?1 AND value = ?2",
                    params![key, old, value],
                )?,
                None => conn.execute(
                    "INSERT INTO kv (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO NOTHING",
                    params![key, value],
                )?,
            };
            Ok(changed == 1)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swap_writes_only_over_the_value_it_expects() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();

        assert!(storage.swap_value("k", None, "a").unwrap());
        assert!(!storage.swap_value("k", None, "b").unwrap());
        assert!(!storage.swap_value("k", Some("stale"), "c").unwrap());
        assert_eq!(storage.get_value("k").unwrap().as_deref(), Some("a"));

        assert!(storage.swap_value("k", Some("a"), "d").unwrap());
        assert_eq!(storage.get_value("k").unwrap().as_deref(), Some("d"));
    }
}
