//! The latest pictures, so that scrolling back or opening one again is quick.

use std::{collections::VecDeque, path::PathBuf, sync::Arc, time::SystemTime};

use reqwest::Url;

use super::Picture;

const MAX_KEPT_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Origin {
    Web(Url),
    Icon(Url),
    File {
        path: PathBuf,
        bytes: u64,
        changed: Option<SystemTime>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Key {
    pub origin: Origin,
    pub large: bool,
}

/// Newest last. A few hundred at most, so looking through them is cheap.
#[derive(Default)]
pub(super) struct Kept(VecDeque<(Key, Arc<Picture>)>);

impl Kept {
    pub fn get(&mut self, key: &Key) -> Option<Arc<Picture>> {
        let place = self.0.iter().position(|(known, _)| known == key)?;
        let entry = self.0.remove(place)?;
        let picture = Arc::clone(&entry.1);
        self.0.push_back(entry);
        Some(picture)
    }

    pub fn put(&mut self, key: Key, picture: Arc<Picture>) {
        self.0.retain(|(known, _)| *known != key);
        self.0.push_back((key, picture));
        let mut bytes: usize = self.0.iter().map(|(_, picture)| picture.data.len()).sum();
        while bytes > MAX_KEPT_BYTES {
            let Some((_, oldest)) = self.0.pop_front() else {
                break;
            };
            bytes -= oldest.data.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lets_go_of_what_was_not_used_for_longest() {
        let key = |name: &str| Key {
            origin: Origin::Web(
                Url::parse("https://example.com")
                    .unwrap()
                    .join(name)
                    .unwrap(),
            ),
            large: false,
        };
        let picture = Arc::new(Picture {
            media_type: "image/jpeg",
            data: vec![0; MAX_KEPT_BYTES / 2],
            width: 1,
            height: 1,
        });
        let mut kept = Kept::default();
        kept.put(key("a"), Arc::clone(&picture));
        kept.put(key("b"), Arc::clone(&picture));
        assert!(kept.get(&key("a")).is_some());
        kept.put(key("c"), picture);
        assert!(kept.get(&key("a")).is_some() && kept.get(&key("c")).is_some());
        assert!(kept.get(&key("b")).is_none());
        let other = Key {
            large: true,
            ..key("a")
        };
        assert!(kept.get(&other).is_none());
    }
}
