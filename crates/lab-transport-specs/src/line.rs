//! Line-based ASCII: one command line, then at most one reply line.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

/// One device's line protocol: how a command line is built and ended, how a reply line ends, and how fast commands
/// may follow each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineFormat {
    /// Before every command, such as a pump's address (`/1`); often empty.
    pub prefix: &'static str,
    /// Between the command and its first argument.
    pub args_start: &'static str,
    /// Between two arguments.
    pub args_separator: &'static str,
    /// After every command, such as `"\r\n"`; the device frames commands on its last byte.
    pub terminator: &'static str,
    /// After every reply, such as `"\r\n"`; the client frames replies on its last byte, and surrounding whitespace is
    /// trimmed from every line, so only that byte has to be right.
    pub reply_terminator: &'static str,
    /// Longest line accepted in either direction, not counting the byte that ends it.
    pub max_len: usize,
    /// Shortest pause between the end of one exchange and the next command.
    pub min_gap: Duration,
}

impl LineFormat {
    /// The line for `command` with `args`, without its terminator.
    pub fn command(&self, command: &str, args: &[&str]) -> String {
        let mut line = format!("{}{command}", self.prefix);
        if !args.is_empty() {
            line.push_str(self.args_start);
            line.push_str(&args.join(self.args_separator));
        }
        line
    }

    /// The command and its arguments in `line`, which has no terminator: the inverse of [`LineFormat::command`].
    /// A run of separators counts as one; `None` means the line lacks the prefix or a command.
    /// With an empty `args_start` the format cannot tell where the command ends, so the whole line is the command, and
    /// arguments glued onto it are for the device's spec to read; the same goes for an empty `args_separator` and the
    /// arguments.
    pub fn split<'a>(&self, line: &'a str) -> Option<(&'a str, Vec<&'a str>)> {
        let line = line.strip_prefix(self.prefix)?;
        let (command, args) = match self.args_start {
            "" => (line, ""),
            start => line
                .split_once(start)
                .map_or((line, ""), |(command, args)| {
                    (command, args.trim_start_matches(start))
                }),
        };
        if command.is_empty() {
            return None;
        }
        let args = match self.args_separator {
            "" => Vec::from([args]),
            separator => args.split(separator).collect(),
        };
        Some((
            command,
            args.into_iter().filter(|arg| !arg.is_empty()).collect(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDRESSED: LineFormat = LineFormat {
        prefix: "/1",
        args_start: "",
        args_separator: ",",
        terminator: "\r",
        reply_terminator: "\r\n",
        max_len: 80,
        min_gap: Duration::ZERO,
    };

    /// NAMUR's shape with an address and commas, so neither delimiter is a space.
    const COMMAS: LineFormat = LineFormat {
        prefix: "/1",
        args_start: " ",
        args_separator: ",",
        ..ADDRESSED
    };

    #[test]
    fn split_is_the_inverse_of_command() {
        let cases: [(&str, &[&str]); 3] = [("Z", &[]), ("V", &["300"]), ("A", &["300", "5"])];
        for (command, args) in cases {
            let line = COMMAS.command(command, args);
            assert_eq!(
                COMMAS.split(&line),
                Some((command, args.to_vec())),
                "{line}"
            );
        }
    }

    #[test]
    fn split_reads_a_run_of_separators_as_one() {
        assert_eq!(
            COMMAS.split("/1A  300,,5"),
            Some(("A", ["300", "5"].to_vec()))
        );
    }

    #[test]
    fn split_rejects_a_line_without_its_prefix_or_a_command() {
        for line in ["A 300", "/1", "/1 300", ""] {
            assert_eq!(COMMAS.split(line), None, "{line:?}");
        }
    }

    #[test]
    fn split_leaves_glued_arguments_on_the_command() {
        assert_eq!(ADDRESSED.split("/1A300,5"), Some(("A300,5", Vec::new())));
    }

    #[test]
    fn a_command_line_has_its_prefix_and_delimiters_and_no_terminator() {
        assert_eq!(ADDRESSED.command("Z", &[]), "/1Z");
        assert_eq!(ADDRESSED.command("A", &["300", "5"]), "/1A300,5");
    }
}
