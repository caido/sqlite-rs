mod errors;

use crate::lquery::errors::LqueryError;

#[derive(Debug, Clone)]
pub struct Lquery {
    elements: Vec<String>,
}

impl Lquery {
    pub fn new(input: &str) -> Result<Self, LqueryError> {
        if input.is_empty() {
            return Err(LqueryError::EmptyElement);
        }

        let elements: Vec<String> = input.split('.').map(str::to_owned).collect();

        if elements.iter().any(|element| element.is_empty()) {
            return Err(LqueryError::EmptyElement);
        }

        Ok(Self { elements })
    }

    pub fn matches(&self, path: &str) -> bool {
        if path.is_empty() {
            return false;
        }

        let labels: Vec<&str> = path.split('.').collect();
        self.matches_from(&labels, 0, 0)
    }

    fn matches_from(&self, labels: &[&str], label_index: usize, pattern_index: usize) -> bool {
        if pattern_index == self.elements.len() {
            return label_index == labels.len();
        }

        let element = &self.elements[pattern_index];

        if element == "*" {
            for next_label_index in label_index..=labels.len() {
                if self.matches_from(labels, next_label_index, pattern_index + 1) {
                    return true;
                }
            }

            return false;
        }

        match labels.get(label_index) {
            Some(label) if *label == element.as_str() => {
                self.matches_from(labels, label_index + 1, pattern_index + 1)
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches_path(path: &str, pattern: &str) -> bool {
        Lquery::new(pattern).unwrap().matches(path)
    }

    #[test]
    fn matches_exact_path() {
        assert!(matches_path("A.B.C", "A.B.C"));
        assert!(!matches_path("A.B.C", "A.B"));
        assert!(!matches_path("A.B", "A.B.C"));
        assert!(!matches_path("A.B.C", "A.X.C"));
    }

    #[test]
    fn star_matches_zero_or_more_labels() {
        assert!(matches_path("A.C", "A.*.C"));
        assert!(matches_path("A.B.C", "A.*.C"));
        assert!(matches_path("A.B.D.C", "A.*.C"));

        assert!(matches_path("A", "*.A"));
        assert!(matches_path("A", "A.*"));
        assert!(matches_path("A.B.C", "*"));
    }

    #[test]
    fn multiple_stars_backtrack_to_find_a_match() {
        assert!(matches_path("A.B.C.B.D", "*.B.*.D"));
        assert!(!matches_path("A.B.C", "*.B.*.D"));
    }

    #[test]
    fn labels_must_match_exactly() {
        assert!(matches_path("A.B.C", "A.B.C"));
        assert!(!matches_path("A.BC.C", "A.B.C"));
    }

    #[test]
    fn rejects_empty_or_malformed_patterns() {
        assert!(Lquery::new("").is_err());
        assert!(Lquery::new("A..B").is_err());
    }
}
