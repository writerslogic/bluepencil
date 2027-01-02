use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// Source and prose share this buffer while no markup has been masked.
#[derive(Debug, Clone, Default, Eq)]
pub struct DocumentText(Arc<String>);

impl DocumentText {
    pub(super) fn shared_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl From<String> for DocumentText {
    fn from(value: String) -> Self {
        Self(Arc::new(value))
    }
}

impl From<DocumentText> for String {
    fn from(value: DocumentText) -> Self {
        Arc::unwrap_or_clone(value.0)
    }
}

impl From<&DocumentText> for String {
    fn from(value: &DocumentText) -> Self {
        value.as_str().to_owned()
    }
}

impl Deref for DocumentText {
    type Target = String;

    fn deref(&self) -> &String {
        &self.0
    }
}

impl DerefMut for DocumentText {
    fn deref_mut(&mut self) -> &mut String {
        Arc::make_mut(&mut self.0)
    }
}

impl AsRef<str> for DocumentText {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl<T: AsRef<str> + ?Sized> PartialEq<T> for DocumentText {
    fn eq(&self, other: &T) -> bool {
        self.as_str() == other.as_ref()
    }
}

impl std::fmt::Display for DocumentText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self)
    }
}

impl serde::Serialize for DocumentText {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self)
    }
}
