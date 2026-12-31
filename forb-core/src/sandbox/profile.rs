//! The files that a game may use, as rules for any system's sandbox.

use std::path::{Path, PathBuf};

use super::limits::real;

#[cfg(any(target_os = "macos", all(test, unix)))]
use {
    super::limits::home_folder,
    crate::{ForbError, ForbResult},
    std::ffi::CString,
};

/// Which files a game can use.
#[derive(Debug, Default)]
pub(super) struct Profile {
    rules: Vec<Rule>,
}

/// A file or folder that a game can use.
#[derive(Debug)]
pub(super) struct Rule {
    /// Whether it can also change it.
    pub(super) write: bool,
    /// Where links end.
    pub(super) path: PathBuf,
    /// How Forb calls it, which can be a link.
    #[cfg(target_os = "linux")]
    pub(super) given: PathBuf,
}

impl Profile {
    /// Lets the game read these paths, leaving out what isn't there, blocking.
    pub(super) fn read(&mut self, path: &Path) {
        self.add(path, false);
    }

    /// Lets the game read and change these paths, leaving out what isn't there, blocking.
    pub(super) fn write(&mut self, path: &Path) {
        self.add(path, true);
    }

    /// Adds a rule for where `path` really is, blocking.
    fn add(&mut self, path: &Path, write: bool) {
        // The system only looks at where links end.
        if let Ok(real) = real(path) {
            self.rules.push(Rule {
                write,
                path: real,
                #[cfg(target_os = "linux")]
                given: path.to_path_buf(),
            });
        }
    }

    /// How many rules there are.
    pub(super) fn len(&self) -> usize {
        self.rules.len()
    }

    /// The rules in the order that they were added.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn rules(&self) -> &[Rule] {
        &self.rules
    }
}

/// How macOS's sandbox wants it, in the language that
/// <https://reverse.put.as/wp-content/uploads/2011/09/Apple-Sandbox-Guide-v1.0.pdf> describes.
#[cfg(any(target_os = "macos", all(test, unix)))]
impl Profile {
    /// The profile's text, where the system puts `tag` on every report about it, blocking.
    pub(super) fn text(&self, tag: &str) -> String {
        let rules = self.rules.iter().enumerate();
        // Nothing in a parameter can become a rule.
        let rules: String = rules
            .map(|(index, rule)| {
                // The ones in `base.sb`.
                let function = match (rule.write, rule.path.is_dir()) {
                    (false, true) => "read-folder",
                    (false, false) => "read-file",
                    (true, true) => "write-folder",
                    (true, false) => "write-file",
                };
                let parameter = parameter(index);
                format!("({function} (param \"{parameter}\"))\n")
            })
            .collect();
        let (base, protect) = (include_str!("base.sb"), include_str!("protect.sb"));
        format!("(version 1)\n(deny default (with message \"{tag}\"))\n{base}\n{rules}{protect}")
    }

    /// The names and values that the text needs.
    pub(super) fn parameters(&self) -> ForbResult<Vec<(CString, CString)>> {
        let text = |path: &Path| {
            let text = path.to_str().and_then(|it| CString::new(it).ok());
            text.ok_or_else(|| ForbError::UnsafePath(path.display().to_string()))
        };
        let mut parameters = vec![(c"HOME".into(), text(&home_folder()?)?)];
        for (index, rule) in self.rules.iter().enumerate() {
            let name = CString::new(parameter(index)).unwrap_or_default();
            parameters.push((name, text(&rule.path)?));
        }
        Ok(parameters)
    }
}

/// The name of a path in the profile's text.
#[cfg(any(target_os = "macos", all(test, unix)))]
fn parameter(index: usize) -> String {
    format!("PATH_{index}")
}

#[cfg(all(test, unix))]
mod test_profile {
    use std::{fs, os::unix::fs::symlink};

    use super::Profile;

    #[test]
    fn paths_are_parameters() {
        let root = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(root.path()).unwrap();
        let folder = root.join("a \") (allow default)");
        fs::create_dir(&folder).unwrap();
        fs::write(root.join("file"), "").unwrap();
        symlink(&folder, root.join("link")).unwrap();

        let mut profile = Profile::default();
        profile.write(&root.join("link"));
        profile.read(&root.join("file"));
        profile.read(&root.join("missing"));
        assert_eq!(profile.len(), 2);

        let text = profile.text("forb-test");
        assert!(text.starts_with("(version 1)\n(deny default (with message \"forb-test\"))\n"));
        assert!(
            text.contains("\n(write-folder (param \"PATH_0\"))\n(read-file (param \"PATH_1\"))\n")
        );
        assert!(!text.contains("(allow default)"));
        let parameters = profile.parameters().unwrap();
        assert_eq!(parameters[0].0.as_c_str(), c"HOME");
        assert_eq!(parameters[1].0.as_c_str(), c"PATH_0");
        assert_eq!(parameters[1].1.to_str().unwrap(), folder.to_str().unwrap());
    }

    /// A missing one would only show up on a Mac.
    #[test]
    fn brackets_match() {
        let mut depth = 0;
        for line in Profile::default().text("x").lines() {
            let mut in_text = false;
            for c in line.chars() {
                match c {
                    '"' => in_text = !in_text,
                    ';' if !in_text => break,
                    '(' if !in_text => depth += 1,
                    ')' if !in_text => depth -= 1,
                    _ => {}
                }
                assert!(depth >= 0, "{line}");
            }
            assert!(!in_text, "{line}");
        }
        assert_eq!(depth, 0);
    }
}
