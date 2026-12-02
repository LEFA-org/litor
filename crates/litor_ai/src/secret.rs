//! A secret that cannot be printed by accident.

use std::fmt;

/// An API key, held in memory. Its `Debug` and `Display` say nothing about
/// what it is: not its length, not a prefix, not the last four characters.
///
/// The only way to the text is [`Secret::expose`], and the only caller of
/// that is the code that puts it in a request header.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The text. For the request header, nowhere else.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(…)")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_prints_as_nothing() {
        let s = Secret::new("AIzaSyDUMMY-not-a-real-key");
        for shown in [format!("{s:?}"), format!("{s:#?}"), format!("{s}"), format!("{:?}", Some(&s)), format!("{:?}", vec![s.clone()])] {
            assert!(!shown.contains("AIza") && !shown.contains("DUMMY") && !shown.contains("real"), "{shown}");
        }
        assert_eq!(s.expose(), "AIzaSyDUMMY-not-a-real-key");
    }
}
