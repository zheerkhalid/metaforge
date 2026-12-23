//! The command line: `--show` and `--clean`.

use crate::engine::{self, CleanJob, Output};
use crate::meta::{CatSet, Category, CleanOptions, Preset};
use std::path::PathBuf;

pub const USAGE: &str = "MetaForge: see and remove hidden information in files before sharing them

  MetaForge.exe [files or folders]   open the window with these files
  MetaForge.exe --show <file> [--json]
                                     print what is hidden in a file
  MetaForge.exe --clean <files or folders> [options]
        --preset all|location-names|custom   what to remove (default: all)
        --remove location,people,device,dates,software,description,hidden,windows
                                     the categories for --preset custom
        --out <folder>               save cleaned copies in this folder
        --suffix <text>              save copies next to the originals (default: _clean)
        --replace                    overwrite the originals (after verifying the result)
        --drop-orientation           also remove the photo orientation
        --drop-color-profile         also remove colour profiles
        --new-file-dates             do not copy the original file dates
        --json                       print the report as JSON
  MetaForge.exe --export <files or folders> --out <file.csv|file.json>
                                     save all metadata as CSV or JSON
  MetaForge.exe --register-menu      add the Explorer right-click entries (this user only)
  MetaForge.exe --unregister-menu    remove them
  MetaForge.exe --demo               show invented files; nothing is read or changed
  MetaForge.exe --screenshot <png> [--view <name>] [--light]
                                     render a view of the demo to a PNG and exit
  MetaForge.exe --selftest           create sample files in a temporary folder and
                                     check reading, cleaning and editing of every format

Exit codes: 0 done, 1 some files failed or were not fully cleaned, 2 usage error.
MetaForge makes no network requests.";

/// Arguments after `flag` up to the next `--option`.
fn values_after(args: &[String], flag: &str) -> Vec<String> {
    let Some(i) = args.iter().position(|a| a == flag) else {
        return Vec::new();
    };
    args[i + 1..]
        .iter()
        .take_while(|a| !a.starts_with("--"))
        .cloned()
        .collect()
}

fn value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// The options `--clean` understands; anything else is a typing mistake that
/// must not be ignored (a misspelt `--preset` would remove the wrong things).
const CLEAN_OPTIONS: &[&str] = &[
    "--clean",
    "--preset",
    "--remove",
    "--out",
    "--suffix",
    "--replace",
    "--drop-orientation",
    "--drop-color-profile",
    "--new-file-dates",
    "--json",
];

/// The files to work on, and whether every given path exists (missing ones
/// are named on the error output).
fn files_of(args: &[String], flag: &str) -> (Vec<PathBuf>, bool) {
    let paths: Vec<PathBuf> = values_after(args, flag)
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let missing = engine::missing(&paths);
    for p in &missing {
        eprintln!("Not found: {}", p.display());
    }
    (engine::expand(&paths), missing.is_empty())
}

/// `--show`: prints the fields of one or more files.
pub fn show(args: &[String]) -> i32 {
    if values_after(args, "--show").is_empty() {
        eprintln!("--show needs a file.");
        return 2;
    }
    let (files, found) = files_of(args, "--show");
    let metas: Vec<_> = files.iter().map(|p| engine::inspect(p)).collect();
    let code = if found && metas.iter().all(|m| m.error.is_none()) {
        0
    } else {
        1
    };
    if args.iter().any(|a| a == "--json") {
        println!("{}", engine::to_json(&metas));
        return code;
    }
    for m in &metas {
        println!("{}", m.path.display());
        println!("  {}", m.format.name());
        let flags = m.flags();
        if flags.is_empty() {
            println!("  Nothing personal found.");
        } else {
            let list: Vec<&str> = flags.iter().map(|f| f.long_label()).collect();
            println!("  {}", list.join(", "));
        }
        if let Some(e) = &m.error {
            println!("  Problem: {e}");
        }
        for cat in Category::ALL {
            let fields: Vec<_> = m.by_category(cat).collect();
            if fields.is_empty() {
                continue;
            }
            println!("  {}", cat.title());
            for f in fields {
                println!("    {}: {}  [{}]", f.label, f.value, f.source);
            }
        }
        for n in &m.notes {
            println!("  Note: {n}");
        }
        println!();
    }
    code
}

/// Parses the clean options from the command line.
pub fn parse_job(args: &[String]) -> Result<CleanJob, String> {
    if let Some(bad) = args
        .iter()
        .find(|a| a.starts_with("--") && !CLEAN_OPTIONS.contains(&a.as_str()))
    {
        return Err(format!("Unknown option {bad}. See --help."));
    }
    for flag in ["--preset", "--remove", "--out", "--suffix"] {
        if args.iter().any(|a| a == flag) && value(args, flag).is_none_or(|v| v.starts_with("--")) {
            return Err(format!("{flag} needs a value."));
        }
    }
    let targets = ["--replace", "--out", "--suffix"]
        .iter()
        .filter(|f| args.iter().any(|a| a == *f))
        .count();
    if targets > 1 {
        return Err("Use only one of --replace, --out and --suffix.".into());
    }
    let preset = match value(args, "--preset") {
        Some(p) => Preset::from_key(&p).ok_or_else(|| format!("Unknown preset \"{p}\"."))?,
        None if args.iter().any(|a| a == "--remove") => Preset::Custom,
        None => Preset::Everything,
    };
    let mut custom = CatSet::EMPTY;
    if let Some(list) = value(args, "--remove") {
        for key in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let cat =
                Category::from_key(key).ok_or_else(|| format!("Unknown category \"{key}\"."))?;
            custom.insert(cat);
        }
    }
    if preset == Preset::Custom && custom.is_empty() {
        return Err("--preset custom needs --remove with at least one category.".into());
    }
    let output = if args.iter().any(|a| a == "--replace") {
        Output::Replace
    } else if let Some(dir) = value(args, "--out") {
        Output::Folder(PathBuf::from(dir))
    } else {
        Output::Suffix(value(args, "--suffix").unwrap_or_else(|| "_clean".into()))
    };
    Ok(CleanJob {
        opts: CleanOptions {
            remove: preset.categories(custom),
            keep_orientation: !args.iter().any(|a| a == "--drop-orientation"),
            keep_color_profile: !args.iter().any(|a| a == "--drop-color-profile"),
        },
        output,
        keep_file_dates: !args.iter().any(|a| a == "--new-file-dates"),
    })
}

/// `--clean`: cleans files and prints a report.
pub fn clean(args: &[String]) -> i32 {
    let job = match parse_job(args) {
        Ok(j) => j,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let (files, found) = files_of(args, "--clean");
    if files.is_empty() {
        eprintln!("No files to clean.");
        return if found { 2 } else { 1 };
    }
    let json = args.iter().any(|a| a == "--json");
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let results = engine::clean_batch(&files, &job, &cancel, |done, total, r| {
        if !json {
            let state = match (&r.error, r.left.is_empty(), r.already_clean) {
                (Some(e), _, _) => format!("FAILED: {e}"),
                (None, false, _) => format!("NOT FULLY CLEANED: {} left", r.left.len()),
                (None, true, true) => "nothing to remove".into(),
                (None, true, false) => format!("removed {} fields, verified", r.removed.len()),
            };
            println!("[{done}/{total}] {}: {state}", r.src.display());
        }
    });
    let summary = engine::summarize(&results);
    if json {
        #[derive(serde::Serialize)]
        struct Out<'a> {
            summary: &'a engine::Summary,
            files: &'a [engine::CleanResult],
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&Out {
                summary: &summary,
                files: &results
            })
            .unwrap_or_default()
        );
    } else {
        println!(
            "{} files: {} cleaned, {} had nothing to remove, {} failed, {} not fully cleaned.",
            summary.files,
            summary.cleaned,
            summary.already_clean,
            summary.failed,
            summary.not_verified
        );
    }
    if summary.failed + summary.not_verified > 0 || !found {
        1
    } else {
        0
    }
}

/// `--export`: all metadata of files to CSV or JSON.
pub fn export(args: &[String]) -> i32 {
    let Some(out) = value(args, "--out")
        .filter(|v| !v.starts_with("--"))
        .map(PathBuf::from)
    else {
        eprintln!("--export needs --out <file.csv|file.json>.");
        return 2;
    };
    let (files, found) = files_of(args, "--export");
    if files.is_empty() {
        eprintln!("No files to export.");
        return if found { 2 } else { 1 };
    }
    let metas: Vec<_> = files.iter().map(|p| engine::inspect(p)).collect();
    let text = if out
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        engine::to_json(&metas)
    } else {
        engine::to_csv(&metas)
    };
    match std::fs::write(&out, text) {
        Ok(()) => {
            println!("{} files written to {}", metas.len(), out.display());
            if found {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!("{}: {e}", out.display());
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn missing_files_are_an_error() {
        let dir = std::env::temp_dir().join(format!("metaforge-cli-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let there = dir.join("a.txt").to_string_lossy().into_owned();
        let gone = dir.join("gone.jpg").to_string_lossy().into_owned();
        let csv = dir.join("out.csv").to_string_lossy().into_owned();
        std::fs::write(&there, b"x").unwrap();
        let run = |f: fn(&[String]) -> i32, a: &[&str]| {
            f(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(run(show, &["--show", &there]), 0);
        assert_eq!(run(show, &["--show", &gone]), 1);
        assert_eq!(run(clean, &["--clean", &gone]), 1);
        assert_eq!(run(clean, &["--clean", &there, &gone]), 1);
        assert_eq!(run(export, &["--export", &gone, "--out", &csv]), 1);
        assert!(!std::path::Path::new(&csv).exists());
        assert_eq!(run(export, &["--export", "--out", &csv]), 2);
        assert_eq!(run(export, &["--export", &there, "--out", &csv]), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn job_parsing() {
        let j = parse_job(&args("--clean a.jpg")).unwrap();
        assert!(j.opts.is_everything());
        assert_eq!(j.output, Output::Suffix("_clean".into()));
        let j = parse_job(&args("--clean a.jpg --preset location-names --out D:\\x")).unwrap();
        assert!(j.opts.removes(Category::Location) && !j.opts.removes(Category::Dates));
        assert_eq!(j.output, Output::Folder(PathBuf::from("D:\\x")));
        let j = parse_job(&args("--clean a --remove dates,device --replace")).unwrap();
        assert!(j.opts.removes(Category::Dates) && j.opts.removes(Category::Device));
        assert!(!j.opts.removes(Category::People));
        assert_eq!(j.output, Output::Replace);
        assert!(parse_job(&args("--clean a --preset custom")).is_err());
        assert!(parse_job(&args("--clean a --remove nonsense")).is_err());
        assert!(parse_job(&args("--clean a --out")).is_err());
        assert!(parse_job(&args("--clean a --out --json")).is_err());
        assert!(parse_job(&args("--clean a --repalce")).is_err());
        assert!(parse_job(&args("--clean a --replace --out b")).is_err());
        assert_eq!(
            values_after(&args("--clean a b --out c"), "--clean"),
            vec!["a".to_string(), "b".to_string()]
        );
    }
}
