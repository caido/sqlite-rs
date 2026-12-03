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

    pub fn nlevel(&self) -> usize {
        self.label_offsets.len()
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_empty() {
        let t = Ltree::parse("").unwrap();
        assert_eq!(t.nlevel(), 0);
        assert_eq!(t.as_str(), "");
    }

    #[test]
    fn test_parse_single() {
        let t = Ltree::parse("hello").unwrap();
        assert_eq!(t.nlevel(), 1);
        assert_eq!(t.label(0), Some("hello"));
    }

    #[test]
    fn test_parse_multi() {
        let t = Ltree::parse("Top.Science.Astronomy").unwrap();
        assert_eq!(t.nlevel(), 3);
        assert_eq!(t.label(0), Some("Top"));
        assert_eq!(t.label(1), Some("Science"));
        assert_eq!(t.label(2), Some("Astronomy"));
        assert_eq!(t.labels(), vec!["Top", "Science", "Astronomy"]);
    }

    #[test]
    fn test_parse_with_underscore_hyphen() {
        let t = Ltree::parse("a_b.c-d.e123").unwrap();
        assert_eq!(t.nlevel(), 3);
    }

    #[test]
    fn test_parse_invalid_chars() {
        assert!(Ltree::parse("a.b c").is_err());
        assert!(Ltree::parse("a..b").is_err());
        assert!(Ltree::parse(".a").is_err());
        assert!(Ltree::parse("a.").is_err());
        assert!(Ltree::parse("a.b!c").is_err());
    }

}
