//! Command-line arguments.

use std::ffi::OsString;
use std::path::PathBuf;

pub const USAGE: &str = "\
Usage: termi [options] [-e <command> [<argument>...]]

Options:
  -e, --command <command> [<argument>...]
                          Run the command instead of the shell in the first
                          pane. Everything after it is passed to the command.
  -d, --working-directory <directory>
                          Start the first pane in this directory.
      --default-config    Show every setting at its default, settings added
                          since your config file was made included.
  -h, --help              Show this help.
  -V, --version           Show the version.";

/// A program to run in place of the shell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Command {
    pub program: String,
    pub args: Vec<String>,
}

/// What the command line asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    /// Runs in the first pane of the first window.
    pub command: Option<Command>,
    /// Where the first pane starts.
    pub working_directory: Option<PathBuf>,
}

/// The command line asks for something other than a window.
#[derive(Debug, PartialEq, Eq)]
pub enum Exit {
    Help,
    Version,
    DefaultConfig,
    /// Something is wrong with the arguments.
    Usage(String),
}

impl Args {
    /// Read the arguments after the program name.
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, Exit> {
        let mut parsed = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let arg = text(arg)?;
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) if name.starts_with("--") => (name, Some(value.to_owned())),
                _ => (arg.as_str(), None),
            };
            match name {
                "-h" | "--help" => return Err(Exit::Help),
                "-V" | "--version" => return Err(Exit::Version),
                "--default-config" => return Err(Exit::DefaultConfig),
                "-e" | "--command" => {
                    let program = match inline {
                        Some(program) => program,
                        None => text(args.next().ok_or_else(|| missing(name))?)?,
                    };
                    if program.is_empty() {
                        return Err(missing(name));
                    }
                    let args = args.map(text).collect::<Result<_, _>>()?;
                    parsed.command = Some(Command { program, args });
                    break;
                }
                "-d" | "--working-directory" => {
                    let directory = match inline {
                        Some(directory) => PathBuf::from(directory),
                        None => PathBuf::from(args.next().ok_or_else(|| missing(name))?),
                    };
                    parsed.working_directory = Some(directory);
                }
                // macOS once passed this to apps started from the Finder.
                _ if name.starts_with("-psn_") => (),
                _ => return Err(Exit::Usage(format!("unknown argument: {arg}"))),
            }
        }
        Ok(parsed)
    }

    /// Make the working directory absolute and check that it is a directory.
    pub fn resolve(&mut self) -> Result<(), String> {
        let Some(directory) = &self.working_directory else {
            return Ok(());
        };
        let absolute = std::path::absolute(directory)
            .map_err(|err| format!("{}: {err}", directory.display()))?;
        if !absolute.is_dir() {
            return Err(format!("{}: not a directory", directory.display()));
        }
        self.working_directory = Some(absolute);
        Ok(())
    }
}

fn missing(name: &str) -> Exit {
    Exit::Usage(format!("{name} needs a value"))
}

/// An argument as text. Paths are the only arguments that may be anything
/// else, and they are not read through this.
fn text(arg: OsString) -> Result<String, Exit> {
    arg.into_string()
        .map_err(|arg| Exit::Usage(format!("not valid UTF-8: {}", arg.to_string_lossy())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, Exit> {
        Args::parse(args.iter().map(OsString::from))
    }

    fn command(program: &str, args: &[&str]) -> Option<Command> {
        Some(Command {
            program: program.to_owned(),
            args: args.iter().map(|&arg| arg.to_owned()).collect(),
        })
    }

    #[test]
    fn no_arguments_open_the_shell_at_home() {
        assert_eq!(parse(&[]), Ok(Args::default()));
    }

    #[test]
    fn everything_after_the_command_is_its_arguments() {
        let args = parse(&["-e", "vim", "-d", "notes.md", "--help"]).unwrap();
        assert_eq!(args.command, command("vim", &["-d", "notes.md", "--help"]));
        assert_eq!(args.working_directory, None);
        assert_eq!(
            parse(&["--command=htop"]).unwrap().command,
            command("htop", &[])
        );
    }

    #[test]
    fn the_working_directory_comes_with_or_without_an_equals_sign() {
        for args in [
            &["-d", "/tmp"][..],
            &["--working-directory", "/tmp"],
            &["--working-directory=/tmp"],
        ] {
            assert_eq!(
                parse(args).unwrap().working_directory,
                Some(PathBuf::from("/tmp"))
            );
        }
        let args = parse(&["-d", "/tmp", "-e", "ls", "-l"]).unwrap();
        assert_eq!(args.working_directory, Some(PathBuf::from("/tmp")));
        assert_eq!(args.command, command("ls", &["-l"]));
    }

    #[test]
    fn help_version_and_the_default_config_win() {
        assert_eq!(parse(&["-d", "/tmp", "--help"]), Err(Exit::Help));
        assert_eq!(parse(&["-V"]), Err(Exit::Version));
        assert_eq!(
            parse(&["-d", "/tmp", "--default-config"]),
            Err(Exit::DefaultConfig)
        );
    }

    #[test]
    fn mistakes_are_named() {
        assert_eq!(
            parse(&["--bogus"]),
            Err(Exit::Usage("unknown argument: --bogus".to_owned()))
        );
        assert_eq!(
            parse(&["-e"]),
            Err(Exit::Usage("-e needs a value".to_owned()))
        );
        assert_eq!(
            parse(&["--command="]),
            Err(Exit::Usage("--command needs a value".to_owned()))
        );
        assert_eq!(
            parse(&["-d"]),
            Err(Exit::Usage("-d needs a value".to_owned()))
        );
        assert_eq!(parse(&["-psn_0_12345"]), Ok(Args::default()));
    }

    #[test]
    fn the_working_directory_must_exist() {
        let mut args = Args {
            working_directory: Some(PathBuf::from("/definitely/not/here")),
            ..Args::default()
        };
        assert!(args.resolve().is_err());
        let mut args = Args {
            working_directory: Some(PathBuf::from(".")),
            ..Args::default()
        };
        args.resolve().unwrap();
        assert!(args.working_directory.unwrap().is_absolute());
    }
}
