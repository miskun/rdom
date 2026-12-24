//! `rdom-showcase` binary entry point.
//!
//! Builds the page and runs it at a location: each demo is at `/<slug>`,
//! and the page's `navigate` listener shows it (`rdom_showcase::nav`).
//!
//! ## CLI
//!
//! - `cargo run -p rdom-showcase` — opens to `DEMOS[0]` (Hello World).
//! - `cargo run -p rdom-showcase -- --demo <slug>` — opens directly
//!   to the named demo. The slug matches `Demo::slug()` (e.g.
//!   `layout/hello-world`, `events/counter-button`).
//! - `cargo run -p rdom-showcase -- --list` — print every registered
//!   demo's slug + title and exit.
//! - `cargo run -p rdom-showcase -- --help` — usage + slug list.

use std::error::Error;
use std::process::ExitCode;

use rdom_showcase::{DEMOS, assemble, demo_href, shell::base_stylesheet};
use rdom_tui::{App, TuiDom};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let start = match parse_args(&args) {
        Ok(CliAction::Run { at }) => at,
        Ok(CliAction::List) => {
            print_demo_list();
            return ExitCode::SUCCESS;
        }
        Ok(CliAction::Help) => {
            print_help();
            return ExitCode::SUCCESS;
        }
        Err(msg) => {
            eprintln!("rdom-showcase: {msg}");
            eprintln!();
            print_help();
            return ExitCode::from(2);
        }
    };
    match run(&start) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rdom-showcase: {err}");
            ExitCode::FAILURE
        }
    }
}

/// What the parsed CLI tells the binary to do.
#[derive(Debug)]
enum CliAction {
    /// Start at this location.
    Run {
        at: String,
    },
    List,
    Help,
}

/// Parse the argv tail (after the program name). Returns the
/// action to take or an error message describing the problem.
fn parse_args(args: &[String]) -> Result<CliAction, String> {
    let mut i = 0;
    let mut at = "/".to_string();
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => return Ok(CliAction::Help),
            "--list" => return Ok(CliAction::List),
            "--demo" => {
                let slug = args
                    .get(i + 1)
                    .ok_or_else(|| "--demo requires a slug argument".to_string())?;
                let idx = DEMOS.iter().position(|d| d.slug() == slug).ok_or_else(|| {
                    format!("no demo with slug {slug:?} — use `--list` to see registered demos")
                })?;
                at = demo_href(idx);
                i += 2;
            }
            other => return Err(format!("unrecognized argument: {other}")),
        }
    }
    Ok(CliAction::Run { at })
}

fn print_help() {
    println!("rdom-showcase — browsable TUI demos for the rdom substrate");
    println!();
    println!("Usage:");
    println!("  rdom-showcase                    # open to the first demo");
    println!("  rdom-showcase --demo <slug>      # open directly to a named demo");
    println!("  rdom-showcase --list             # list every registered demo");
    println!("  rdom-showcase --help             # this message");
    println!();
    println!("Slugs:");
    for demo in DEMOS {
        println!("  {} — {}", demo.slug(), demo.title());
    }
}

fn print_demo_list() {
    for demo in DEMOS {
        println!("{}\t{}", demo.slug(), demo.title());
    }
}

fn run(at: &str) -> Result<(), Box<dyn Error>> {
    let mut dom: TuiDom = TuiDom::new();
    assemble(&mut dom);
    App::new(dom, base_stylesheet())?.with_location(at)?.run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_args_defaults_to_first_demo() {
        match parse_args(&[]).unwrap() {
            CliAction::Run { at } => {
                assert_eq!(at, "/");
                let at = rdom_tui::prelude::Location::parse(&at).unwrap();
                assert_eq!(rdom_showcase::demo_at(&at), Some(0));
            }
            _ => panic!("expected Run"),
        }
    }

    #[test]
    fn help_flag_returns_help_action() {
        for flag in &["--help", "-h"] {
            match parse_args(&args(&[flag])).unwrap() {
                CliAction::Help => {}
                _ => panic!("expected Help"),
            }
        }
    }

    #[test]
    fn list_flag_returns_list_action() {
        match parse_args(&args(&["--list"])).unwrap() {
            CliAction::List => {}
            _ => panic!("expected List"),
        }
    }

    #[test]
    fn demo_flag_resolves_known_slug() {
        match parse_args(&args(&["--demo", "events/counter-button"])).unwrap() {
            CliAction::Run { at } => {
                assert_eq!(at, "/events/counter-button");
            }
            _ => panic!("expected Run"),
        }
    }

    #[test]
    fn demo_flag_with_unknown_slug_errors() {
        let err = parse_args(&args(&["--demo", "no-such-demo"])).unwrap_err();
        assert!(err.contains("no-such-demo"), "{err}");
        assert!(err.contains("--list"), "{err}");
    }

    #[test]
    fn demo_flag_without_argument_errors() {
        let err = parse_args(&args(&["--demo"])).unwrap_err();
        assert!(err.contains("requires"), "{err}");
    }

    #[test]
    fn unknown_argument_errors() {
        let err = parse_args(&args(&["--bogus"])).unwrap_err();
        assert!(err.contains("--bogus"), "{err}");
    }

    #[test]
    fn multiple_demo_flags_last_one_wins() {
        // Repeated `--demo X --demo Y` — last wins (POSIX-ish
        // convention). Pin the behavior so a future refactor
        // doesn't silently swap to "first wins" or "error".
        let slug_a = DEMOS[0].slug();
        let slug_b = DEMOS[2].slug();
        match parse_args(&args(&["--demo", slug_a, "--demo", slug_b])).unwrap() {
            CliAction::Run { at } => assert_eq!(at, format!("/{slug_b}")),
            _ => panic!("expected Run"),
        }
    }

    #[test]
    fn list_short_circuits_after_demo() {
        // `--demo X --list` — list trumps; never enters TUI.
        // Useful for "show me the demo list, but I've been
        // running this command with --demo before."
        let slug = DEMOS[0].slug();
        match parse_args(&args(&["--demo", slug, "--list"])).unwrap() {
            CliAction::List => {}
            _ => panic!("expected List"),
        }
    }

    #[test]
    fn help_short_circuits_after_demo() {
        let slug = DEMOS[0].slug();
        match parse_args(&args(&["--demo", slug, "--help"])).unwrap() {
            CliAction::Help => {}
            _ => panic!("expected Help"),
        }
    }

    #[test]
    fn list_flag_before_demo_short_circuits() {
        // `--list --demo X` — list trumps regardless of position
        // (it returns immediately on first sight).
        match parse_args(&args(&["--list", "--demo", "events/counter-button"])).unwrap() {
            CliAction::List => {}
            _ => panic!("expected List"),
        }
    }

    #[test]
    fn unknown_flag_after_demo_errors() {
        // Error should still propagate even if a valid `--demo`
        // preceded the bogus arg.
        let slug = DEMOS[0].slug();
        let err = parse_args(&args(&["--demo", slug, "--bogus"])).unwrap_err();
        assert!(err.contains("--bogus"), "{err}");
    }
}
