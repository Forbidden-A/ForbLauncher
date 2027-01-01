//! Maven coordinates, by which mod loaders name their libraries.

/// A Maven coordinate, e.g., "net.neoforged:neoform:1.21.1:mappings@txt".
#[derive(Debug, PartialEq, Eq)]
pub(super) struct MavenId<'a> {
    group: &'a str,
    artifact: &'a str,
    version: &'a str,
    classifier: Option<&'a str>,
    extension: &'a str,
}

impl<'a> MavenId<'a> {
    /// Reads a coordinate, or returns `None` if it has too few or too many parts.
    pub(super) fn parse(text: &'a str) -> Option<Self> {
        let (text, extension) = text.split_once('@').unwrap_or((text, "jar"));
        let mut parts = text.split(':');
        let id = Self {
            group: parts.next()?,
            artifact: parts.next()?,
            version: parts.next()?,
            classifier: parts.next(),
            extension,
        };
        parts.next().is_none().then_some(id)
    }

    /// Where the file is in a Maven repository, and in `libraries/`.
    pub(super) fn path(&self) -> String {
        let Self {
            group,
            artifact,
            version,
            classifier,
            extension,
        } = self;
        let classifier = classifier.map(|it| format!("-{it}")).unwrap_or_default();
        let group = group.replace('.', "/");
        format!("{group}/{artifact}/{version}/{artifact}-{version}{classifier}.{extension}")
    }

    /// Whether both are the same library, in any version.
    pub(super) fn same_library(&self, other: &Self) -> bool {
        (self.group, self.artifact, self.classifier)
            == (other.group, other.artifact, other.classifier)
    }
}

#[cfg(test)]
mod test_maven {
    use super::MavenId;

    #[test]
    fn paths() {
        for (id, path) in [
            (
                "org.ow2.asm:asm:9.7.1",
                "org/ow2/asm/asm/9.7.1/asm-9.7.1.jar",
            ),
            (
                "net.neoforged:neoforge:21.1.268:client",
                "net/neoforged/neoforge/21.1.268/neoforge-21.1.268-client.jar",
            ),
            (
                "net.neoforged:neoform:1.21.1-20240808.144430:mappings@txt",
                "net/neoforged/neoform/1.21.1-20240808.144430/neoform-1.21.1-20240808.144430-mappings.txt",
            ),
            ("a:b:1@zip", "a/b/1/b-1.zip"),
        ] {
            assert_eq!(MavenId::parse(id).unwrap().path(), path);
        }
        assert_eq!(MavenId::parse("a:b"), None);
        assert_eq!(MavenId::parse("a:b:c:d:e"), None);
    }

    #[test]
    fn versions_of_a_library() {
        let same = |a, b| {
            let (a, b) = (MavenId::parse(a), MavenId::parse(b));
            a.unwrap().same_library(&b.unwrap())
        };
        assert!(same("org.ow2.asm:asm:9.7", "org.ow2.asm:asm:9.8"));
        assert!(!same("org.ow2.asm:asm:9.7", "org.ow2.asm:asm-tree:9.7"));
        assert!(!same(
            "org.lwjgl:lwjgl:3",
            "org.lwjgl:lwjgl:3:natives-macos"
        ));
    }
}
