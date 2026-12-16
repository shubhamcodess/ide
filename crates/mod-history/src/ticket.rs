//! Ticket keys such as `ABC-123` in branch names and summaries.

/// Letters, digits and any non-ASCII byte count as part of a word.
fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || !c.is_ascii()
}

/// The first ticket key in `text`: two to ten upper-case letters or digits
/// starting with a letter, a hyphen, then one to seven digits, standing
/// alone (not inside a longer word or number).
#[must_use]
pub fn ticket(text: &str) -> Option<String> {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let boundary = i == 0 || !word(b[i - 1]);
        if boundary && b[i].is_ascii_uppercase() {
            let mut j = i;
            while j < b.len() && (b[j].is_ascii_uppercase() || b[j].is_ascii_digit()) {
                j += 1;
            }
            let key_len = j - i;
            if (2..=10).contains(&key_len) && j < b.len() && b[j] == b'-' {
                let mut k = j + 1;
                while k < b.len() && b[k].is_ascii_digit() {
                    k += 1;
                }
                let digits = k - j - 1;
                let ends = k == b.len() || !word(b[k]);
                if (1..=7).contains(&digits) && ends {
                    // All bytes in i..k are ASCII, so this is a char boundary.
                    return text.get(i..k).map(str::to_owned);
                }
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::ticket;

    #[test]
    fn finds_keys_in_branches_and_text() {
        assert_eq!(ticket("feature/PAY-142-retry"), Some("PAY-142".into()));
        assert_eq!(ticket("Committed abc1234: PAY-7 fix"), Some("PAY-7".into()));
        assert_eq!(ticket("OPS2-15"), Some("OPS2-15".into()));
        assert_eq!(ticket("é ABC-1é"), None);
        assert_eq!(ticket("é ABC-1 ok"), Some("ABC-1".into()));
    }

    #[test]
    fn ignores_lookalikes() {
        assert_eq!(ticket("release-2024"), None);
        assert_eq!(ticket("UTF-8"), Some("UTF-8".into()));
        assert_eq!(ticket("xABC-12"), None);
        assert_eq!(ticket("ABC-12345678"), None);
        assert_eq!(ticket("A-1"), None);
        assert_eq!(ticket("ABC-"), None);
    }
}
