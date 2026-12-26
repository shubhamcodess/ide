//! Output as a person reads it: colours left out, and what a program wrote
//! over (progress, an edited line) as it stood in the end.

/// Skips an escape sequence after its ESC; answers with its parameters and
/// last letter when it is a control sequence.
fn sequence(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<(String, char)> {
    match chars.next()? {
        '[' => {
            let mut args = String::new();
            for c in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&c) {
                    return Some((args, c));
                }
                args.push(c);
            }
            None
        }
        // A title or a link: up to BEL or ESC \.
        ']' | 'P' | '_' | '^' => {
            while let Some(c) = chars.next() {
                if c == '\u{7}' {
                    break;
                }
                if c == '\u{1b}' {
                    chars.next_if_eq(&'\\');
                    break;
                }
            }
            None
        }
        '(' | ')' | '#' | '%' => {
            chars.next();
            None
        }
        _ => None,
    }
}

/// The text of terminal output. Screens of full-screen programs are left out.
pub(crate) fn plain(raw: &str) -> String {
    let mut done = String::with_capacity(raw.len());
    let mut line: Vec<char> = Vec::new();
    let mut at = 0usize;
    let mut full_screen = false;
    let mut chars = raw.chars().peekable();
    let end = |line: &mut Vec<char>, done: &mut String| {
        let text: String = line.drain(..).collect();
        done.push_str(text.trim_end());
    };
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            let Some((args, last)) = sequence(&mut chars) else {
                continue;
            };
            if matches!(args.as_str(), "?1049" | "?47" | "?1047") {
                full_screen = last == 'h';
                continue;
            }
            let n = args.parse::<usize>().unwrap_or(0);
            match last {
                'K' | 'J' if n == 0 => line.truncate(at),
                'K' if n == 1 => line.iter_mut().take(at + 1).for_each(|c| *c = ' '),
                'K' => line.clear(),
                'C' => at = at.saturating_add(n.max(1)).min(MOST_COLUMNS),
                'D' => at = at.saturating_sub(n.max(1)),
                'G' => at = n.saturating_sub(1).min(MOST_COLUMNS),
                _ => {}
            }
            continue;
        }
        if full_screen {
            continue;
        }
        match c {
            '\n' => {
                end(&mut line, &mut done);
                done.push('\n');
                at = 0;
            }
            '\r' => at = 0,
            '\u{8}' => at = at.saturating_sub(1),
            '\t' => at = (at / 8 + 1) * 8,
            c if c.is_control() => {}
            c => {
                if line.len() <= at {
                    line.resize(at + 1, ' ');
                }
                if let Some(cell) = line.get_mut(at) {
                    *cell = c;
                }
                at += 1;
            }
        }
    }
    end(&mut line, &mut done);
    done
}

/// No line of a terminal is wider; a made-up move must not take memory.
const MOST_COLUMNS: usize = 2000;

/// Whether the shell takes pasted text as one piece now ("bracketed paste").
pub(crate) fn takes_paste(raw: &str) -> bool {
    match (raw.rfind("\u{1b}[?2004h"), raw.rfind("\u{1b}[?2004l")) {
        (Some(on), Some(off)) => on > off,
        (on, _) => on.is_some(),
    }
}

/// A command as it may be typed: no key presses but line ends and tabs.
pub(crate) fn typed(text: &str) -> String {
    text.replace("\r\n", "\n")
        .trim_matches('\n')
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_reads_as_it_stood_in_the_end() {
        let raw = "\u{1b}[1m\u{1b}[7m%\u{1b}[27m      \r \r\u{1b}[J~ $ ls\u{8}\u{8}\u{1b}[Kmake\r\n\
                   10%\r55%\r100% done\r\n\u{1b}]0;title\u{7}\u{1b}[32mok\u{1b}[0m\ta\r\n";
        assert_eq!(plain(raw), "~ $ make\n100% done\nok      a\n");
        assert_eq!(plain("a\u{1b}[?1049hscreen\u{1b}[?1049lb"), "ab");
        assert_eq!(plain("a\u{1b}[99999999Cb").len(), MOST_COLUMNS + 1);
        assert_eq!(plain("\u{1b}["), "");
    }

    #[test]
    fn a_command_presses_no_keys() {
        assert_eq!(typed("\nls\u{1b}[201~\u{3}\r\nrm x\n"), "ls[201~\nrm x");
        assert!(takes_paste("\u{1b}[?2004l..\u{1b}[?2004h$ "));
        assert!(!takes_paste("\u{1b}[?2004h$ make\u{1b}[?2004l"));
        assert!(!takes_paste("$ "));
    }
}
