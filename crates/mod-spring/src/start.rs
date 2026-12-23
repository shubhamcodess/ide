//! The files of a new Spring Boot application, from our own templates: no web
//! service is asked and nothing is unpacked.

use serde::{Deserialize, Serialize};

/// What the person chose.
#[derive(Debug, Clone, Deserialize)]
pub struct New {
    /// Shown name, also `spring.application.name`.
    pub name: String,
    /// `com.acme`.
    pub group: String,
    /// `orders`.
    pub artifact: String,
    /// Package of the application; group and artifact when empty.
    #[serde(default)]
    pub package: String,
    /// Java version.
    pub java: u8,
    /// Kotlin sources.
    #[serde(default)]
    pub kotlin: bool,
    /// Version of the Kotlin plugin.
    #[serde(default)]
    pub kotlin_version: String,
    /// Gradle instead of Maven.
    #[serde(default)]
    pub gradle: bool,
    /// Version of Spring Boot.
    pub boot: String,
    /// `web`, `data-jpa`: names of starters without the front part.
    #[serde(default)]
    pub starters: Vec<String>,
}

/// A file to write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct File {
    /// Below the new folder.
    pub path: String,
    /// All of it.
    pub text: String,
}

fn plain(what: &str, v: &str, more: &str) -> Result<(), String> {
    let good = !v.is_empty()
        && v.starts_with(|c: char| c.is_ascii_alphanumeric())
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || more.contains(c))
        && !v.contains("..")
        && !v.ends_with('.');
    if good {
        Ok(())
    } else {
        Err(format!("`{v}` is no {what}"))
    }
}

/// A library of the new build; Spring Boot gives its version.
struct Dep {
    group: &'static str,
    artifact: String,
    /// `runtime`, `provided` or nothing, as Maven says it.
    scope: &'static str,
}

impl Dep {
    fn starter(artifact: String) -> Self {
        Self {
            group: "org.springframework.boot",
            artifact,
            scope: "",
        }
    }
}

/// What a choice stands for: most are starters, some are libraries beside them.
fn dep_of(name: &str, boot4: bool) -> Dep {
    let (group, artifact, scope) = match name {
        // A starter of its own since Spring Boot 4.
        "kafka" if !boot4 => ("org.springframework.kafka", "spring-kafka", ""),
        "web" if boot4 => ("org.springframework.boot", "spring-boot-starter-webmvc", ""),
        "postgresql" => ("org.postgresql", "postgresql", "runtime"),
        "h2" => ("com.h2database", "h2", "runtime"),
        "lombok" => ("org.projectlombok", "lombok", "provided"),
        _ => return Dep::starter(format!("spring-boot-starter-{name}")),
    };
    Dep {
        group,
        artifact: artifact.to_owned(),
        scope,
    }
}

/// The files, or what is wrong with a choice.
///
/// # Errors
/// When a name cannot be used.
pub fn files(n: &New) -> Result<Vec<File>, String> {
    plain("group", &n.group, "._")?;
    plain("artifact", &n.artifact, "-_.")?;
    plain("version", &n.boot, ".-")?;
    if n.kotlin {
        plain("Kotlin version", &n.kotlin_version, ".-")?;
    }
    for s in &n.starters {
        plain("starter", s, "-")?;
    }
    if n.name.contains(['<', '&', '\n', '"', '\\', '$']) || n.name.trim().is_empty() {
        return Err(format!("`{}` is no name", n.name));
    }
    let package = if n.package.is_empty() {
        let last: String = n
            .artifact
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '.')
            .collect();
        format!("{}.{}", n.group, last.to_lowercase())
    } else {
        n.package.clone()
    };
    plain("package", &package, "._")?;
    let mut class: String = n
        .artifact
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect::<String>())
                .unwrap_or_default()
        })
        .collect();
    if class.starts_with(|c: char| c.is_ascii_digit()) {
        class = format!("App{class}");
    }
    let class = format!("{class}Application");
    let (lang, ext) = if n.kotlin {
        ("kotlin", "kt")
    } else {
        ("java", "java")
    };
    let dir = package.replace('.', "/");
    let boot4 = n
        .boot
        .split('.')
        .next()
        .and_then(|m| m.parse().ok())
        .is_some_and(|m: u32| m >= 4);
    let mut starters: Vec<Dep> = n.starters.iter().map(|s| dep_of(s, boot4)).collect();
    if !starters
        .iter()
        .any(|d| d.artifact.starts_with("spring-boot-starter"))
    {
        starters.insert(0, Dep::starter("spring-boot-starter".to_owned()));
    }
    let mut out = vec![if n.gradle {
        File {
            path: "build.gradle.kts".to_owned(),
            text: gradle(n, &starters),
        }
    } else {
        File {
            path: "pom.xml".to_owned(),
            text: pom(n, &starters),
        }
    }];
    if n.gradle {
        out.push(File {
            path: "settings.gradle.kts".to_owned(),
            text: format!("rootProject.name = \"{}\"\n", n.artifact),
        });
    }
    let (main, test) = if n.kotlin {
        (
            format!(
                "package {package}\n\nimport org.springframework.boot.autoconfigure.SpringBootApplication\nimport org.springframework.boot.runApplication\n\n@SpringBootApplication\nclass {class}\n\nfun main(args: Array<String>) {{\n    runApplication<{class}>(*args)\n}}\n"
            ),
            format!(
                "package {package}\n\nimport org.junit.jupiter.api.Test\nimport org.springframework.boot.test.context.SpringBootTest\n\n@SpringBootTest\nclass {class}Tests {{\n\n    @Test\n    fun contextLoads() {{\n    }}\n}}\n"
            ),
        )
    } else {
        (
            format!(
                "package {package};\n\nimport org.springframework.boot.SpringApplication;\nimport org.springframework.boot.autoconfigure.SpringBootApplication;\n\n@SpringBootApplication\npublic class {class} {{\n\n    public static void main(String[] args) {{\n        SpringApplication.run({class}.class, args);\n    }}\n}}\n"
            ),
            format!(
                "package {package};\n\nimport org.junit.jupiter.api.Test;\nimport org.springframework.boot.test.context.SpringBootTest;\n\n@SpringBootTest\nclass {class}Tests {{\n\n    @Test\n    void contextLoads() {{\n    }}\n}}\n"
            ),
        )
    };
    out.push(File {
        path: format!("src/main/{lang}/{dir}/{class}.{ext}"),
        text: main,
    });
    out.push(File {
        path: format!("src/test/{lang}/{dir}/{class}Tests.{ext}"),
        text: test,
    });
    out.push(File {
        path: "src/main/resources/application.yml".to_owned(),
        text: format!("spring:\n  application:\n    name: {}\n", n.artifact),
    });
    out.push(File {
        path: ".gitignore".to_owned(),
        text: "target/\nbuild/\n.gradle/\n*.class\n.idea/\n.vscode/\n.DS_Store\n".to_owned(),
    });
    Ok(out)
}

fn pom(n: &New, starters: &[Dep]) -> String {
    let dep = |g: &str, a: &str, scope: &str| {
        let scope = if scope.is_empty() {
            String::new()
        } else {
            format!("\n            <scope>{scope}</scope>")
        };
        format!(
            "        <dependency>\n            <groupId>{g}</groupId>\n            <artifactId>{a}</artifactId>{scope}\n        </dependency>\n"
        )
    };
    let mut deps: String = starters
        .iter()
        .map(|d| dep(d.group, &d.artifact, d.scope))
        .collect();
    let (mut props, mut build) = (String::new(), String::new());
    if n.kotlin {
        deps.push_str(&dep("org.jetbrains.kotlin", "kotlin-reflect", ""));
        deps.push_str(&dep("org.jetbrains.kotlin", "kotlin-stdlib", ""));
        props = format!(
            "\n        <kotlin.version>{}</kotlin.version>",
            n.kotlin_version
        );
        build = "        <sourceDirectory>${project.basedir}/src/main/kotlin</sourceDirectory>\n        <testSourceDirectory>${project.basedir}/src/test/kotlin</testSourceDirectory>\n".to_owned();
    }
    deps.push_str(&dep(
        "org.springframework.boot",
        "spring-boot-starter-test",
        "test",
    ));
    let jpa = starters.iter().any(|d| d.artifact.ends_with("-jpa"));
    let kotlin = if n.kotlin {
        let (jpa_plugin, jpa_dep) = if jpa {
            (
                "\n                        <plugin>jpa</plugin>",
                "\n                    <dependency>\n                        <groupId>org.jetbrains.kotlin</groupId>\n                        <artifactId>kotlin-maven-noarg</artifactId>\n                        <version>${kotlin.version}</version>\n                    </dependency>",
            )
        } else {
            ("", "")
        };
        format!(
            "            <plugin>\n                <groupId>org.jetbrains.kotlin</groupId>\n                <artifactId>kotlin-maven-plugin</artifactId>\n                <configuration>\n                    <args>\n                        <arg>-Xjsr305=strict</arg>\n                    </args>\n                    <compilerPlugins>\n                        <plugin>spring</plugin>{jpa_plugin}\n                    </compilerPlugins>\n                </configuration>\n                <dependencies>\n                    <dependency>\n                        <groupId>org.jetbrains.kotlin</groupId>\n                        <artifactId>kotlin-maven-allopen</artifactId>\n                        <version>${{kotlin.version}}</version>\n                    </dependency>{jpa_dep}\n                </dependencies>\n            </plugin>\n"
        )
    } else {
        String::new()
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<project xmlns=\"http://maven.apache.org/POM/4.0.0\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"\n         xsi:schemaLocation=\"http://maven.apache.org/POM/4.0.0 https://maven.apache.org/xsd/maven-4.0.0.xsd\">\n    <modelVersion>4.0.0</modelVersion>\n    <parent>\n        <groupId>org.springframework.boot</groupId>\n        <artifactId>spring-boot-starter-parent</artifactId>\n        <version>{}</version>\n        <relativePath/>\n    </parent>\n    <groupId>{}</groupId>\n    <artifactId>{}</artifactId>\n    <version>0.0.1-SNAPSHOT</version>\n    <name>{}</name>\n    <properties>\n        <java.version>{}</java.version>{props}\n    </properties>\n    <dependencies>\n{deps}    </dependencies>\n    <build>\n{build}        <plugins>\n            <plugin>\n                <groupId>org.springframework.boot</groupId>\n                <artifactId>spring-boot-maven-plugin</artifactId>\n            </plugin>\n{kotlin}        </plugins>\n    </build>\n</project>\n",
        n.boot, n.group, n.artifact, n.name, n.java
    )
}

/// An annotation processor does not see the platform of `implementation`.
fn annotation(d: &Dep) -> String {
    format!(
        "    annotationProcessor(platform(\"org.springframework.boot:spring-boot-dependencies:$boot\"))\n    annotationProcessor(\"{}:{}\")\n",
        d.group, d.artifact
    )
}

fn gradle(n: &New, starters: &[Dep]) -> String {
    let jpa = starters.iter().any(|d| d.artifact.ends_with("-jpa"));
    let mut plugins = String::new();
    if n.kotlin {
        let v = &n.kotlin_version;
        plugins = format!(
            "    kotlin(\"jvm\") version \"{v}\"\n    kotlin(\"plugin.spring\") version \"{v}\"\n"
        );
        if jpa {
            plugins.push_str(&format!("    kotlin(\"plugin.jpa\") version \"{v}\"\n"));
        }
    } else {
        plugins.push_str("    java\n");
    }
    let mut deps: String = starters
        .iter()
        .map(|d| {
            let as_said = |c: &str| format!("    {c}(\"{}:{}\")\n", d.group, d.artifact);
            match d.scope {
                "runtime" => as_said("runtimeOnly"),
                // Made while compiling, so it is asked for twice.
                "provided" => as_said("compileOnly") + &annotation(d),
                _ => as_said("implementation"),
            }
        })
        .collect::<String>()
        .replace("$boot", &n.boot);
    if n.kotlin {
        deps.push_str("    implementation(\"org.jetbrains.kotlin:kotlin-reflect\")\n");
    }
    let compiler = if n.kotlin {
        "\nkotlin {\n    compilerOptions {\n        freeCompilerArgs.addAll(\"-Xjsr305=strict\")\n    }\n}\n"
    } else {
        ""
    };
    format!(
        "plugins {{\n{plugins}    id(\"org.springframework.boot\") version \"{}\"\n}}\n\ngroup = \"{}\"\nversion = \"0.0.1-SNAPSHOT\"\n\njava {{\n    toolchain {{\n        languageVersion = JavaLanguageVersion.of({})\n    }}\n}}\n\nrepositories {{\n    mavenCentral()\n}}\n\ndependencies {{\n    implementation(platform(\"org.springframework.boot:spring-boot-dependencies:{}\"))\n{deps}    testImplementation(\"org.springframework.boot:spring-boot-starter-test\")\n    testRuntimeOnly(\"org.junit.platform:junit-platform-launcher\")\n}}\n{compiler}\ntasks.withType<Test> {{\n    useJUnitPlatform()\n}}\n",
        n.boot, n.group, n.java, n.boot
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_new_application() {
        let mut n = New {
            name: "Orders".into(),
            group: "com.acme".into(),
            artifact: "order-service".into(),
            package: String::new(),
            java: 21,
            kotlin: false,
            kotlin_version: String::new(),
            gradle: false,
            boot: "3.5.11".into(),
            starters: vec!["web".into(), "kafka".into(), "lombok".into()],
        };
        let f = files(&n).unwrap();
        assert!(
            f.iter()
                .any(|f| f.path
                    == "src/main/java/com/acme/orderservice/OrderServiceApplication.java")
        );
        assert!(f[0].text.contains("spring-boot-starter-web"));
        assert!(f[0].text.contains("<artifactId>spring-kafka</artifactId>"));
        assert!(f[0].text.contains("<scope>provided</scope>"));
        n.gradle = true;
        n.boot = "4.0.1".into();
        n.kotlin = true;
        n.kotlin_version = "2.2.0".into();
        let f = files(&n).unwrap();
        assert!(f[0].text.contains("plugin.spring"));
        assert!(f[0].text.contains("starter-kafka\")"));
        assert!(f[0].text.contains(
            "dependencies:4.0.1\"))\n    annotationProcessor(\"org.projectlombok:lombok"
        ));
        n.artifact = "../x".into();
        assert!(files(&n).is_err());
    }
}
