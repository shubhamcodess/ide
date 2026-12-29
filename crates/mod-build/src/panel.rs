//! What the Maven and Gradle window shows without running either: the modules,
//! the profiles, and the plugins with the goals their descriptors name.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use roxmltree::{Document, Node};
use serde::Serialize;

use crate::local::Local;
use crate::model::Project;

const APACHE: &str = "org.apache.maven.plugins";
const FAR: usize = 20;

/// Goals of the plugins every build has, for when their descriptors are not here yet.
const USUAL: &[(&str, &str, &[&str])] = &[
    ("maven-clean-plugin", "clean", &["clean", "help"]),
    (
        "maven-resources-plugin",
        "resources",
        &["copy-resources", "help", "resources", "testResources"],
    ),
    (
        "maven-compiler-plugin",
        "compiler",
        &["compile", "help", "testCompile"],
    ),
    ("maven-surefire-plugin", "surefire", &["help", "test"]),
    ("maven-jar-plugin", "jar", &["help", "jar", "test-jar"]),
    ("maven-war-plugin", "war", &["exploded", "help", "war"]),
    (
        "maven-install-plugin",
        "install",
        &["help", "install", "install-file"],
    ),
    (
        "maven-deploy-plugin",
        "deploy",
        &["deploy", "deploy-file", "help"],
    ),
    (
        "maven-site-plugin",
        "site",
        &[
            "attach-descriptor",
            "deploy",
            "help",
            "run",
            "site",
            "stage",
        ],
    ),
];

/// A profile that can be switched on.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ProfileOf {
    /// Its id.
    pub id: String,
    /// On without being asked for.
    pub default: bool,
    /// The file that has it: a build file, or `settings.xml`.
    pub file: String,
}

/// A goal of a plugin.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Goal {
    /// Its name.
    pub name: String,
    /// What it does, in one sentence.
    pub about: Option<String>,
}

/// A plugin of a module.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Plugin {
    /// `groupId`.
    pub group: String,
    /// `artifactId`.
    pub artifact: String,
    /// The version that will be used, when the files say so.
    pub version: Option<String>,
    /// What goes before the goal: `clean` in `clean:clean`.
    pub prefix: String,
    /// Its goals.
    pub goals: Vec<Goal>,
    /// It is on this computer.
    pub here: bool,
}

fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}
fn children<'a, 'i: 'a>(n: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children()
        .filter(move |c| c.is_element() && c.tag_name().name() == name)
}
fn text(n: Node<'_, '_>, name: &str) -> Option<String> {
    let t = child(n, name)?.text()?.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

fn fill(s: &str, props: &BTreeMap<String, String>) -> String {
    let mut out = s.to_owned();
    for _ in 0..8 {
        let Some(a) = out.find("${") else { break };
        let Some(n) = out.get(a..).and_then(|r| r.find('}')) else {
            break;
        };
        let Some(v) = out.get(a + 2..a + n).and_then(|k| props.get(k)).cloned() else {
            break;
        };
        out.replace_range(a..=a + n, &v);
    }
    out
}

fn profiles_in(src: &str, file: &str, out: &mut Vec<ProfileOf>) {
    let Ok(doc) = Document::parse(src) else {
        return;
    };
    let root = doc.root_element();
    // `settings.xml` may also list the ones that are on.
    let on: Vec<String> = child(root, "activeProfiles")
        .into_iter()
        .flat_map(|n| children(n, "activeProfile"))
        .filter_map(|n| Some(n.text()?.trim().to_owned()))
        .collect();
    for p in child(root, "profiles")
        .into_iter()
        .flat_map(|n| children(n, "profile"))
    {
        let Some(id) = text(p, "id") else { continue };
        if out.iter().any(|x| x.id == id) {
            continue;
        }
        let default = on.contains(&id)
            || child(p, "activation")
                .and_then(|a| text(a, "activeByDefault"))
                .as_deref()
                == Some("true");
        out.push(ProfileOf {
            id,
            default,
            file: file.to_owned(),
        });
    }
}

/// The profiles of a Maven project and of the person's `settings.xml`.
#[must_use]
pub fn profiles(project: &Project, settings: Option<&Path>) -> Vec<ProfileOf> {
    let mut out = Vec::new();
    for f in project.build_files.iter().filter(|f| f.ends_with(".xml")) {
        if let Ok(src) = std::fs::read_to_string(project.root.join(f)) {
            profiles_in(&src, f, &mut out);
        }
    }
    if let Some(src) = settings.and_then(|s| std::fs::read_to_string(s).ok()) {
        profiles_in(&src, "settings.xml", &mut out);
    }
    out
}

/// What the poms of a module say of plugins, the module's own first.
#[derive(Default)]
struct Said {
    props: BTreeMap<String, String>,
    used: Vec<(String, String, Option<String>)>,
    managed: Vec<(String, String, Option<String>)>,
}

fn plugins_in(n: Option<Node<'_, '_>>, out: &mut Vec<(String, String, Option<String>)>) {
    for p in n
        .and_then(|n| child(n, "plugins"))
        .into_iter()
        .flat_map(|n| children(n, "plugin"))
    {
        let Some(artifact) = text(p, "artifactId") else {
            continue;
        };
        let group = text(p, "groupId").unwrap_or_else(|| APACHE.to_owned());
        let version = text(p, "version");
        match out.iter_mut().find(|x| x.0 == group && x.1 == artifact) {
            Some(x) => x.2 = x.2.take().or(version),
            None => out.push((group, artifact, version)),
        }
    }
}

fn read_chain(file: &Path, local: &Local) -> Said {
    let mut out = Said::default();
    let mut next = Some(file.to_path_buf());
    for _ in 0..FAR {
        let Some(file) = next.take() else { break };
        let Ok(src) = std::fs::read_to_string(&file) else {
            break;
        };
        let Ok(doc) = Document::parse(&src) else {
            break;
        };
        let root = doc.root_element();
        let parent = child(root, "parent");
        for (k, v) in [
            ("project.version", text(root, "version")),
            ("project.version", parent.and_then(|p| text(p, "version"))),
            (
                "project.parent.version",
                parent.and_then(|p| text(p, "version")),
            ),
        ] {
            if let Some(v) = v {
                out.props.entry(k.to_owned()).or_insert(v);
            }
        }
        for p in child(root, "properties")
            .into_iter()
            .flat_map(|n| n.children().filter(Node::is_element))
        {
            out.props
                .entry(p.tag_name().name().to_owned())
                .or_insert_with(|| p.text().unwrap_or_default().trim().to_owned());
        }
        let build = child(root, "build");
        plugins_in(build, &mut out.used);
        plugins_in(
            build.and_then(|b| child(b, "pluginManagement")),
            &mut out.managed,
        );
        let Some(p) = parent else { break };
        let (Some(g), Some(a)) = (text(p, "groupId"), text(p, "artifactId")) else {
            break;
        };
        let near = file.parent().map(|d| {
            let at = d.join(text(p, "relativePath").unwrap_or_else(|| "../pom.xml".to_owned()));
            if at.is_dir() { at.join("pom.xml") } else { at }
        });
        let same = |f: &PathBuf| {
            std::fs::read_to_string(f).is_ok_and(|s| {
                Document::parse(&s)
                    .is_ok_and(|d| text(d.root_element(), "artifactId").as_ref() == Some(&a))
            })
        };
        next = near.filter(same).or_else(|| {
            let v = fill(&text(p, "version")?, &out.props);
            local.pom(&g, &a, &v)
        });
    }
    out
}

/// The first sentence, without markup.
fn sentence(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            _ if tag => {}
            c if c.is_whitespace() => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            c => out.push(c),
        }
    }
    let out = out.trim();
    let end = out.find(". ").unwrap_or(out.len());
    let out: String = out
        .get(..end)?
        .trim_end_matches('.')
        .chars()
        .take(200)
        .collect();
    (!out.is_empty()).then_some(out)
}

/// Prefix and goals from the descriptor in a plugin's jar.
fn descriptor(jar: &Path) -> Option<(String, Vec<Goal>)> {
    const MOST: u64 = 8 * 1024 * 1024;
    let mut zip = zip::ZipArchive::new(std::fs::File::open(jar).ok()?).ok()?;
    let mut src = String::new();
    zip.by_name("META-INF/maven/plugin.xml")
        .ok()?
        .take(MOST)
        .read_to_string(&mut src)
        .ok()?;
    goals_of(&src)
}
fn goals_of(src: &str) -> Option<(String, Vec<Goal>)> {
    let doc = Document::parse(src).ok()?;
    let root = doc.root_element();
    let mut goals: Vec<Goal> = children(child(root, "mojos")?, "mojo")
        .filter_map(|m| {
            Some(Goal {
                name: text(m, "goal")?,
                about: text(m, "description").and_then(|d| sentence(&d)),
            })
        })
        .collect();
    goals.sort_by(|a, b| a.name.cmp(&b.name));
    Some((text(root, "goalPrefix")?, goals))
}

fn prefix_of(artifact: &str) -> String {
    artifact
        .strip_prefix("maven-")
        .and_then(|a| a.strip_suffix("-plugin"))
        .or_else(|| artifact.strip_suffix("-maven-plugin"))
        .unwrap_or(artifact)
        .to_owned()
}

/// Descriptors already read, by jar.
type Known = BTreeMap<PathBuf, Option<(String, Vec<Goal>)>>;

fn plugins(file: &Path, packaging: &str, local: &Local, known: &mut Known) -> Vec<Plugin> {
    let said = read_chain(file, local);
    let mut all = said.used;
    let always = [
        "maven-clean-plugin",
        "maven-install-plugin",
        "maven-deploy-plugin",
        "maven-site-plugin",
    ];
    let with_code = [
        "maven-resources-plugin",
        "maven-compiler-plugin",
        "maven-surefire-plugin",
    ];
    let packs: &[&str] = match packaging {
        "war" => &["maven-war-plugin"],
        "pom" => &[],
        _ => &["maven-jar-plugin"],
    };
    let code: &[&str] = if packaging == "pom" { &[] } else { &with_code };
    for a in always.iter().chain(code).chain(packs) {
        if !all.iter().any(|x| x.0 == APACHE && x.1 == *a) {
            all.push((APACHE.to_owned(), (*a).to_owned(), None));
        }
    }
    let mut out: Vec<Plugin> = all
        .into_iter()
        .map(|(group, artifact, version)| {
            let group = fill(&group, &said.props);
            let version = version
                .or_else(|| {
                    said.managed
                        .iter()
                        .find(|m| fill(&m.0, &said.props) == group && m.1 == artifact)
                        .and_then(|m| m.2.clone())
                })
                .map(|v| fill(&v, &said.props))
                .filter(|v| !v.contains("${"));
            let jar = version.clone().map_or_else(
                || {
                    local
                        .versions(&group, &artifact)
                        .iter()
                        .find_map(|v| local.jar(&group, &artifact, v))
                },
                |v| local.jar(&group, &artifact, &v),
            );
            let read = jar.and_then(|j| {
                known
                    .entry(j.clone())
                    .or_insert_with(|| descriptor(&j))
                    .clone()
            });
            let here = read.is_some();
            let (prefix, goals) = read.unwrap_or_else(|| {
                USUAL
                    .iter()
                    .find(|u| group == APACHE && u.0 == artifact)
                    .map_or_else(
                        || (prefix_of(&artifact), Vec::new()),
                        |u| {
                            let goals = u.2.iter().map(|g| Goal {
                                name: (*g).to_owned(),
                                about: None,
                            });
                            (u.1.to_owned(), goals.collect())
                        },
                    )
            });
            Plugin {
                group,
                artifact,
                version,
                prefix,
                goals,
                here,
            }
        })
        .collect();
    out.sort_by(|a, b| a.prefix.cmp(&b.prefix));
    out
}

/// The plugins of each Maven module, by its folder.
#[must_use]
pub fn plugins_of(project: &Project, local: &Local) -> BTreeMap<String, Vec<Plugin>> {
    let mut known = Known::new();
    project
        .modules
        .iter()
        .map(|m| {
            let file = project.root.join(&m.dir).join("pom.xml");
            let packaging = m.packaging.as_deref().unwrap_or("jar");
            (m.dir.clone(), plugins(&file, packaging, local, &mut known))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn profiles_and_plugins_are_read_with_what_the_parent_says() {
        let t = tempfile::tempdir().unwrap();
        let w = |p: &str, s: &str| {
            let f = t.path().join("r").join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, s).unwrap();
        };
        w(
            "pom.xml",
            "<project><groupId>shop</groupId><artifactId>all</artifactId><version>1</version><packaging>pom</packaging>
             <properties><boot>3.4.1</boot></properties><modules><module>app</module></modules>
             <build><pluginManagement><plugins><plugin><groupId>org.springframework.boot</groupId>
             <artifactId>spring-boot-maven-plugin</artifactId><version>${boot}</version></plugin></plugins></pluginManagement></build>
             <profiles><profile><id>dev</id><activation><activeByDefault>true</activeByDefault></activation></profile>
             <profile><id>native</id></profile></profiles></project>",
        );
        w(
            "app/pom.xml",
            "<project><parent><groupId>shop</groupId><artifactId>all</artifactId><version>1</version></parent>
             <artifactId>app</artifactId><build><plugins><plugin><groupId>org.springframework.boot</groupId>
             <artifactId>spring-boot-maven-plugin</artifactId></plugin></plugins></build></project>",
        );
        w(
            "settings.xml",
            "<settings><profiles><profile><id>company</id></profile></profiles>
             <activeProfiles><activeProfile>company</activeProfile></activeProfiles></settings>",
        );
        let p = crate::read(&t.path().join("r")).unwrap().unwrap();
        let s = t.path().join("r/settings.xml");
        let got: Vec<_> = profiles(&p, Some(&s))
            .into_iter()
            .map(|p| (p.id, p.default))
            .collect();
        assert_eq!(
            got,
            [
                ("dev".to_owned(), true),
                ("native".to_owned(), false),
                ("company".to_owned(), true)
            ]
        );
        let all = plugins_of(&p, &Local::new(None, None));
        let boot = all["app"]
            .iter()
            .find(|p| p.prefix == "spring-boot")
            .unwrap();
        assert_eq!(boot.version.as_deref(), Some("3.4.1"));
        assert!(!boot.here && boot.goals.is_empty());
        assert!(
            all["app"]
                .iter()
                .any(|p| p.prefix == "surefire" && p.goals.len() == 2)
        );
        assert!(!all[""].iter().any(|p| p.prefix == "compiler"));
    }

    #[test]
    fn a_descriptor_names_goals_with_one_sentence() {
        let (prefix, goals) = goals_of(
            "<plugin><goalPrefix>jib</goalPrefix><mojos><mojo><goal>build</goal>
             <description>Builds &lt;b&gt;an image&lt;/b&gt;. And more.</description></mojo>
             <mojo><goal>a</goal></mojo></mojos></plugin>",
        )
        .unwrap();
        assert_eq!(prefix, "jib");
        assert_eq!(goals[0].name, "a");
        assert_eq!(goals[1].about.as_deref(), Some("Builds an image"));
    }
}
