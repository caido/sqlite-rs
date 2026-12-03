mod errors;

use errors::LtreeError;

use crate::utils::is_valid_label_byte;

#[derive(Debug, Clone)]
pub(crate) struct Ltree {
    raw: String,
    label_offsets: Vec<(usize, usize)>,
}

impl Ltree {
    pub fn new(input: &str) -> Result<Ltree, LtreeError> {
        if input.is_empty() {
            return Ok(Ltree {
                raw: String::new(),
                label_offsets: Vec::new(),
            });
        }

        let mut offsets = Vec::new();
        let mut label_start = 0;

        for label in input.split('.') {
            let bytes = label.as_bytes();

            if bytes.is_empty() {
                return Err(LtreeError::InvalidLabel(label.to_string()));
            }

            if let Some(i) = bytes.iter().position(|&b| !is_valid_label_byte(b)) {
                return Err(LtreeError::InvalidLabel(
                    String::from_utf8_lossy(&bytes[..=i]).to_string(),
                ));
            }

            let label_len = bytes.len();
            if label_len > 1000 {
                return Err(LtreeError::LabelTooLong(label_len));
            }

            let label_end = label_start + label_len;
            offsets.push((label_start, label_end));
            label_start = label_end + 1;
        }

        if offsets.len() > 65535 {
            return Err(LtreeError::TooManyLabels(offsets.len()));
        }

        Ok(Ltree {
            raw: input.to_string(),
            label_offsets: offsets,
        })
    }

    pub fn is_ancestor_of(&self, other: &Ltree) -> bool {
        if self.nlevel() == 0 {
            return true;
        }

        if self.nlevel() > other.nlevel() {
            return false;
        }

        if self.nlevel() == other.nlevel() {
            return self.raw == other.raw;
        }

        self.raw.len() < other.raw.len()
            && other.raw.as_bytes()[self.raw.len()] == b'.'
            && other.raw.as_bytes()[..self.raw.len()] == *self.raw.as_bytes()
    }

    pub fn nlevel(&self) -> usize {
        self.label_offsets.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Ltree {
        pub fn label_at(&self, i: usize) -> Option<&str> {
            self.label_offsets
                .get(i)
                .map(|(start, end)| &self.raw[*start..*end])
        }

        pub fn labels(&self) -> Vec<&str> {
            self.label_offsets
                .iter()
                .map(|(s, e)| &self.raw[*s..*e])
                .collect()
        }

        pub fn as_str(&self) -> &str {
            &self.raw
        }
    }

    #[test]
    fn test_parse_empty() {
        let t = Ltree::new("").unwrap();
        assert_eq!(t.nlevel(), 0);
        assert_eq!(t.as_str(), "");
    }

    #[test]
    fn test_parse_single() {
        let t = Ltree::new("hello").unwrap();
        assert_eq!(t.nlevel(), 1);
        assert_eq!(t.label_at(0), Some("hello"));
    }

    #[test]
    fn test_parse_multi() {
        let t = Ltree::new("Top.Science.Astronomy").unwrap();
        assert_eq!(t.nlevel(), 3);
        assert_eq!(t.label_at(0), Some("Top"));
        assert_eq!(t.label_at(1), Some("Science"));
        assert_eq!(t.label_at(2), Some("Astronomy"));
        assert_eq!(t.labels(), vec!["Top", "Science", "Astronomy"]);
    }

    #[test]
    fn test_parse_with_underscore_hyphen() {
        let t = Ltree::new("a_b.c-d.e123").unwrap();
        assert_eq!(t.nlevel(), 3);
    }

    #[test]
    fn test_parse_invalid_chars() {
        assert!(Ltree::new("a.b c").is_err());
        assert!(Ltree::new("a..b").is_err());
        assert!(Ltree::new(".a").is_err());
        assert!(Ltree::new("a.").is_err());
        assert!(Ltree::new("a.b!c").is_err());
    }

    #[test]
    fn test_rejects_invalid_format() {
        for input in [".a", "a..b", "a.", "a.b!c"] {
            assert!(
                matches!(Ltree::new(input), Err(LtreeError::InvalidLabel(_))),
                "expected InvalidLabel for {input:?}"
            );
        }
    }

    #[test]
    fn test_is_ancestor() {
        let a = Ltree::new("A.B").unwrap();
        let b = Ltree::new("A.B.C").unwrap();
        let c = Ltree::new("A.B").unwrap();
        let empty = Ltree::new("").unwrap();

        assert!(a.is_ancestor_of(&b));
        assert!(a.is_ancestor_of(&c));
        assert!(!b.is_ancestor_of(&a));
        assert!(empty.is_ancestor_of(&a));
        assert!(empty.is_ancestor_of(&empty));
    }
}
