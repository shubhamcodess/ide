//! What a class of the code is in the database: its table, its columns and
//! where its relations lead, by the annotations of JPA and of Spring Data's
//! relational modules, the naming strategy the settings name, and the defaults
//! of both. Read from the sources, for Java and Kotlin alike (ADR-0083).

use crate::facts::{Ann, Arg, Class, Kind, Member, Span, Ty, find};
use crate::model::{ClassId, Model, shown};

/// Relations deeper than this are not followed; only a mistake is.
const DEEPEST: usize = 12;

/// A name of a table or a column.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Name {
    /// Itself.
    pub text: String,
    /// Written with quotes: capitals count.
    pub exact: bool,
}

impl Name {
    fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            exact: false,
        }
    }
}

/// How the names of classes and properties become names in the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Naming {
    /// Spring Boot's: `orderItem` is `order_item`; whether a digit before a
    /// capital counts as a small letter (Hibernate 6).
    Snake(bool),
    /// As written.
    Same,
}

impl Naming {
    fn of(self, n: &Name) -> Name {
        let Self::Snake(digits) = self else {
            return n.clone();
        };
        let all: Vec<char> = n
            .text
            .chars()
            .map(|c| if c == '.' { '_' } else { c })
            .collect();
        let small = |c: Option<&char>| {
            c.is_some_and(|c| c.is_lowercase() || (digits && c.is_ascii_digit()))
        };
        let mut out = String::new();
        for (i, c) in all.iter().enumerate() {
            let before = i.checked_sub(1).and_then(|b| all.get(b));
            if c.is_uppercase() && small(before) && small(all.get(i + 1)) {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        }
        Name {
            text: out,
            exact: n.exact,
        }
    }
}

/// Where the rows of a relation are found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Join {
    /// It is a value.
    #[default]
    None,
    /// Columns of this table, each with the column of the other one.
    Here(Vec<(Name, Name)>),
    /// The other side says it, in the property of this name.
    Mapped(String),
    /// Columns of the other table, each with the column of this one.
    There(Vec<(Name, Name)>),
    /// A table between: its name, its columns for this one, those for the other.
    Between(Name, Vec<(Name, Name)>, Vec<(Name, Name)>),
    /// Values in a table of their own: its name and its columns for this one.
    Values(Name, Vec<(Name, Name)>),
}

/// A property of an entity.
#[derive(Debug, Clone, Default)]
pub struct Field {
    /// `address.city` for one of an embedded class.
    pub name: String,
    /// Its column, if it has one.
    pub column: Option<Name>,
    /// Its type.
    pub ty: Ty,
    /// Where its type is named.
    pub source: usize,
    /// `value`, `embedded`, `one`, `many`, `values`, `formula`.
    pub kind: &'static str,
    /// Part of the key.
    pub id: bool,
    /// The class at the other end.
    pub to: Option<ClassId>,
    /// How to get there.
    pub join: Join,
    /// Which of the entity's tables has it.
    pub table: usize,
    /// How an enum is kept: `name`, `number`, or empty.
    pub stored: &'static str,
    /// Constants of its enum.
    pub constants: Vec<String>,
    /// What its annotations say about the column.
    pub length: Option<u32>,
    /// `precision`.
    pub precision: Option<u32>,
    /// `scale`.
    pub scale: Option<u32>,
    /// `nullable = false`, `@NotNull` or a primitive.
    pub required: bool,
    /// `unique = true`.
    pub unique: bool,
    /// The type of the column as its annotation has it.
    pub definition: Option<String>,
    /// Kept as a large object.
    pub large: bool,
    /// How a key gets its value: empty, `identity`, `sequence`, `uuid`, `table`.
    pub generated: &'static str,
    /// Changed by a converter: its type says nothing of the column's.
    pub converted: bool,
    /// Where it is.
    pub at: Span,
}

/// How a key gets its value. `AUTO` is a sequence for numbers.
fn generated(anns: &[Ann], ty: &str) -> &'static str {
    if find(anns, &["UuidGenerator"]).is_some() {
        return "uuid";
    }
    let Some(a) = find(anns, &["GeneratedValue"]) else {
        return "";
    };
    let how = a.arg(&["strategy"]).map_or("AUTO", |s| s.raw.as_str());
    match how.rsplit('.').next().unwrap_or(how) {
        "IDENTITY" => "identity",
        "UUID" => "uuid",
        "TABLE" => "table",
        "AUTO" if ty == "UUID" => "uuid",
        _ => "sequence",
    }
}

/// An index the annotations ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    /// Its columns.
    pub columns: Vec<String>,
    /// Whether it is unique.
    pub unique: bool,
}

/// An entity.
#[derive(Debug, Clone, Default)]
pub struct Entity {
    /// Its class.
    pub class: ClassId,
    /// What queries call it.
    pub name: String,
    /// Its table first, then those of the classes it extends (`JOINED`).
    pub tables: Vec<Name>,
    /// The schema its table is in, if one is named.
    pub schema: Option<Name>,
    /// Properties in order.
    pub fields: Vec<Field>,
    /// Only rows with one of these values here are of it (`SINGLE_TABLE`).
    pub only: Option<(Name, Vec<String>)>,
    /// What Hibernate adds to every query for it.
    pub filter: Option<String>,
    /// Indexes it asks for.
    pub indexes: Vec<Index>,
    /// Of Spring Data JDBC or R2DBC: its queries are SQL.
    pub plain: bool,
    /// What could not be read.
    pub notes: Vec<String>,
}

impl Entity {
    /// A property by its whole name.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }

    /// The columns of the key.
    pub fn key(&self) -> impl Iterator<Item = &Field> {
        self.fields.iter().filter(|f| f.id && f.column.is_some())
    }
}

/// One text or number of an annotation, also of one inside another.
fn inside(raw: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = raw.get(from..)?.find(name) {
        let at = from + i;
        from = at + name.len();
        let whole = !raw
            .get(..at)?
            .ends_with(|c: char| c.is_alphanumeric() || c == '_');
        let rest = raw.get(from..)?.trim_start();
        if let (true, Some(v)) = (whole, rest.strip_prefix('=')) {
            let v = v.trim_start();
            return if let Some(t) = v.strip_prefix('"') {
                // `"\"order\""` keeps its inner quotes.
                let mut out = String::new();
                let mut chars = t.chars();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => out.extend(chars.next()),
                        '"' => break,
                        c => out.push(c),
                    }
                }
                Some(out)
            } else {
                Some(
                    v.split([',', ')', '\n'])
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .to_owned(),
                )
            };
        }
    }
    None
}

/// The arguments of each annotation of a name that is written inside a text.
fn nested<'a>(raw: &'a str, name: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = raw.get(from..).and_then(|r| r.find(name)) {
        let at = from + i + name.len();
        from = at;
        let rest = raw.get(at..).unwrap_or_default();
        if !rest.trim_start().starts_with('(') {
            continue;
        }
        let (mut deep, mut text) = (0_i32, false);
        for (j, c) in rest.char_indices() {
            match c {
                '"' if !rest.get(..j).is_some_and(|r| r.ends_with('\\')) => text = !text,
                '(' if !text => deep += 1,
                ')' if !text => {
                    deep -= 1;
                    if deep == 0 {
                        out.push(rest.get(..j).unwrap_or_default());
                        from = at + j;
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// A name with its quotes taken off.
fn unquoted(t: &str) -> Name {
    let t = t.replace("\\\"", "\"");
    let inner = [("\"", "\""), ("`", "`"), ("[", "]")]
        .iter()
        .find_map(|(a, b)| t.strip_prefix(a)?.strip_suffix(b));
    Name {
        text: inner.unwrap_or(&t).to_owned(),
        exact: inner.is_some(),
    }
}

fn number(a: Option<&Ann>, name: &str) -> Option<u32> {
    a?.arg(&[name])?.raw.replace('_', "").parse().ok()
}

const MANY: &[&str] = &[
    "Collection",
    "Iterable",
    "List",
    "MutableCollection",
    "MutableList",
    "MutableSet",
    "Set",
    "SortedSet",
];

/// A property as its class declares it, whichever way.
struct Prop {
    name: String,
    ty: Ty,
    anns: Vec<Ann>,
    at: Span,
}

/// What names go by in one module.
struct Ways {
    naming: Naming,
    schema: Option<Name>,
    note: Option<String>,
}

/// The entity whose properties are read.
struct Whose<'a> {
    id: ClassId,
    plain: bool,
    w: &'a Ways,
    depth: usize,
}

impl Model {
    /// Whether a class is an entity: of JPA, or of Spring Data's relational modules.
    #[must_use]
    pub fn is_entity(&self, id: ClassId) -> bool {
        let Some(c) = self.class(id) else {
            return false;
        };
        c.ann(&["Entity"]).is_some() || self.is_plain_entity(id, c)
    }

    fn is_plain_entity(&self, id: ClassId, c: &Class) -> bool {
        let relational = self.sources.get(id.0).is_some_and(|s| {
            s.facts
                .imports
                .iter()
                .any(|i| i.starts_with("org.springframework.data.relational."))
        });
        c.ann(&["Entity"]).is_none()
            && (relational && c.ann(&["Table"]).is_some()
                || self.beans.iter().any(|b| {
                    b.kind == "repository"
                        && b.types.iter().any(|t| {
                            t.ends_with("R2dbcRepository")
                                || matches!(
                                    t.as_str(),
                                    "ReactiveCrudRepository" | "CoroutineCrudRepository"
                                )
                        })
                        && !b.types.iter().any(|t| t.contains("Mongo"))
                        && self.entity_of(b.class) == Some(id)
                }))
    }

    /// The entity that queries of a module call by this name.
    #[must_use]
    pub fn entity_named(&self, name: &str, from: usize) -> Option<ClassId> {
        let part = self.sources.get(from).map_or(0, |s| s.part);
        let mut found: Vec<ClassId> = Vec::new();
        for (i, s) in self.sources.iter().enumerate() {
            for (j, c) in s.facts.classes.iter().enumerate() {
                let Some(a) = c.ann(&["Entity"]) else {
                    continue;
                };
                let own = a.text(&["name"]).map(|(t, _)| t).filter(|t| !t.is_empty());
                if own.unwrap_or(c.simple()) == name || self.full((i, j)) == name {
                    found.push((i, j));
                }
            }
        }
        let near = |id: &&ClassId| {
            self.sources.get(id.0).is_some_and(|s| {
                self.parts
                    .get(part)
                    .is_some_and(|p| p.reach.contains(&s.part))
            })
        };
        found.iter().find(near).or(found.first()).copied()
    }

    /// What names go by in the module of a source.
    fn ways(&self, source: usize) -> Ways {
        let part = self.sources.get(source).map(|s| s.part);
        let set = |keys: &[&str]| {
            keys.iter().find_map(|k| {
                self.set_in(k, part)
                    .filter(|(f, _)| !f.test)
                    .map(|(_, e)| e.value.trim_matches(['"', '\'']).to_owned())
                    .find(|v| !v.is_empty() && !v.contains("${"))
            })
        };
        let six = self
            .boot
            .as_deref()
            .and_then(|b| b.split('.').next()?.parse::<u32>().ok())
            .is_none_or(|v| v >= 3);
        let way = set(&[
            "spring.jpa.hibernate.naming.physical-strategy",
            "spring.jpa.properties.hibernate.physical_naming_strategy",
        ]);
        let mut note = None;
        let naming = match way.as_deref().map(|w| w.rsplit('.').next().unwrap_or(w)) {
            Some("PhysicalNamingStrategyStandardImpl") => Naming::Same,
            Some(w) if !w.contains("CamelCase") && !w.contains("SpringPhysical") => {
                note = Some(format!(
                    "`{w}` makes the names of tables and columns; it is not read, so they may differ"
                ));
                Naming::Snake(six)
            }
            _ => Naming::Snake(six),
        };
        Ways {
            naming,
            schema: set(&["spring.jpa.properties.hibernate.default_schema"]).map(|s| unquoted(&s)),
            note,
        }
    }

    /// The properties a class declares itself, with the annotations of the
    /// field, the getter and Kotlin's constructor together.
    fn props(&self, id: ClassId, c: &Class) -> Vec<Prop> {
        let kotlin = self.sources.get(id.0).is_some_and(|s| s.facts.kotlin);
        let made = |n: &str| {
            c.members
                .iter()
                .filter(|m| m.kind == Kind::Constructor)
                .flat_map(|m| &m.params)
                .find(|p| p.name == n)
        };
        let getter = |n: &str| {
            c.members.iter().find(|m: &&Member| {
                m.kind == Kind::Method
                    && m.params.is_empty()
                    && m.name
                        .strip_prefix("get")
                        .or_else(|| m.name.strip_prefix("is"))
                        .is_some_and(|r| crate::model::short(r) == n)
            })
        };
        let mut out: Vec<Prop> = c
            .members
            .iter()
            .filter(|m| m.kind == Kind::Field && !m.mods.fixed && !m.mods.unkept)
            .map(|m| {
                let mut anns = m.anns.clone();
                if kotlin {
                    anns.extend(made(&m.name).into_iter().flat_map(|p| p.anns.clone()));
                } else {
                    anns.extend(getter(&m.name).into_iter().flat_map(|g| g.anns.clone()));
                }
                Prop {
                    name: m.name.clone(),
                    ty: m.ty.clone(),
                    anns,
                    at: m.at,
                }
            })
            .collect();
        // A record has only its parts.
        if out.is_empty()
            && let Some(m) = c.members.iter().find(|m| m.kind == Kind::Constructor)
        {
            out.extend(m.params.iter().map(|p| Prop {
                name: p.name.clone(),
                ty: p.ty.clone(),
                anns: p.anns.clone(),
                at: p.at,
            }));
        }
        // The key first: the names of other columns are made of it.
        out.sort_by_key(|p| find(&p.anns, &["Id", "EmbeddedId"]).is_none());
        out
    }

    /// The classes an entity extends that are ours, nearest first, and those
    /// that are not.
    fn above(&self, id: ClassId) -> (Vec<ClassId>, Vec<Ty>) {
        let (mut ours, mut others) = (Vec::new(), Vec::new());
        let mut at = id;
        while ours.len() < DEEPEST {
            let Some(c) = self.class(at) else { break };
            let mut next = None;
            for s in &c.supers {
                match self.resolve(at.0, &s.full) {
                    Some(up) if self.class(up).is_some_and(|c| c.kind == "class") => {
                        next = Some(up);
                    }
                    Some(_) => {}
                    None => others.push(s.clone()),
                }
            }
            match next {
                Some(up) if up != id && !ours.contains(&up) => {
                    ours.push(up);
                    at = up;
                }
                _ => break,
            }
        }
        (ours, others)
    }

    /// The table a class would have by itself.
    fn table_of(&self, id: ClassId, c: &Class, w: &Ways) -> (Name, Option<Name>) {
        let t = c.ann(&["Table"]);
        let named = |names: &[&str]| {
            t.and_then(|a| self.texts(Some(id), a, names).into_iter().next())
                .filter(|n| !n.is_empty())
                .map(|n| unquoted(&n))
        };
        let own = c
            .ann(&["Entity"])
            .and_then(|a| a.text(&["name"]))
            .map(|(t, _)| t)
            .filter(|t| !t.is_empty())
            .unwrap_or(c.simple());
        let plain = c.ann(&["Entity"]).is_none();
        let name = named(if plain { &["value", "name"] } else { &["name"] });
        let name = match name {
            // Spring Data takes a name as it is.
            Some(n) if plain => n,
            Some(n) => w.naming.of(&n),
            None if plain => Naming::Snake(true).of(&Name::plain(own)),
            None => w.naming.of(&Name::plain(own)),
        };
        let schema = named(&["schema"])
            .or_else(|| named(&["catalog"]))
            .map(|n| if plain { n } else { w.naming.of(&n) })
            .or_else(|| w.schema.clone());
        (name, schema)
    }

    /// What an entity is in the database; `None` when the class is none.
    #[must_use]
    pub fn entity(&self, id: ClassId) -> Option<Entity> {
        self.entity_within(id, 0)
    }

    fn entity_within(&self, id: ClassId, depth: usize) -> Option<Entity> {
        if depth > DEEPEST || !self.is_entity(id) {
            return None;
        }
        let c = self.class(id)?;
        let w = self.ways(id.0);
        let plain = c.ann(&["Entity"]).is_none();
        let (table, schema) = self.table_of(id, c, &w);
        let mut e = Entity {
            class: id,
            name: c
                .ann(&["Entity"])
                .and_then(|a| a.text(&["name"]))
                .map(|(t, _)| t)
                .filter(|t| !t.is_empty())
                .unwrap_or(c.simple())
                .to_owned(),
            tables: vec![table],
            schema,
            plain,
            notes: w.note.iter().filter(|_| !plain).cloned().collect(),
            filter: c.ann(&["SQLRestriction", "Where"]).and_then(|a| {
                self.texts(Some(id), a, &["value", "clause"])
                    .into_iter()
                    .next()
            }),
            ..Entity::default()
        };
        let (up, others) = self.above(id);
        let parents: Vec<ClassId> = up
            .iter()
            .copied()
            .filter(|p| self.class(*p).is_some_and(|c| c.ann(&["Entity"]).is_some()))
            .collect();
        let strategy = std::iter::once(&id)
            .chain(&parents)
            .rev()
            .find_map(|p| self.class(*p)?.ann(&["Inheritance"]))
            .and_then(|a| a.arg(&["strategy", "value"]))
            .map_or("SINGLE_TABLE", |a| {
                ["TABLE_PER_CLASS", "JOINED"]
                    .into_iter()
                    .find(|s| a.raw.ends_with(s))
                    .unwrap_or("SINGLE_TABLE")
            });
        if let Some(root) = parents.last().copied() {
            let table = |p: ClassId| self.class(p).map(|c| self.table_of(p, c, &w));
            match strategy {
                "JOINED" => {
                    e.tables
                        .extend(parents.iter().filter_map(|p| table(*p)).map(|t| t.0));
                }
                "SINGLE_TABLE" => {
                    if let Some((t, s)) = table(root) {
                        e.tables = vec![t];
                        e.schema = s;
                    }
                    e.only = self.kinds(id, root, &w);
                }
                _ => {}
            }
        }
        // Which class has a property says in which table it is.
        let mut chain = vec![(id, 0_usize)];
        let mut table = 0;
        for p in &up {
            if strategy == "JOINED" && parents.contains(p) {
                table += 1;
            }
            chain.push((*p, table));
        }
        let mut fields: Vec<Field> = Vec::new();
        let me = Whose {
            id,
            plain,
            w: &w,
            depth,
        };
        for (class, table) in chain.iter().rev() {
            let Some(c) = self.class(*class) else {
                continue;
            };
            // What a plain class above an entity has is not kept.
            if *class != id && !plain && c.ann(&["Entity", "MappedSuperclass"]).is_none() {
                continue;
            }
            for p in self.props(*class, c) {
                let over = Over::of(c.anns.iter().chain(&p.anns));
                self.add_field(&p, class.0, *table, "", &over, &me, &mut fields);
            }
        }
        // The nearest declaration of a name counts.
        let mut seen = std::collections::BTreeSet::new();
        fields.reverse();
        fields.retain(|f| seen.insert(f.name.clone()));
        fields.reverse();
        for s in &others {
            match s.name.as_str() {
                "AbstractPersistable" | "AbstractAuditable" => {
                    if !fields.iter().any(|f| f.id) {
                        fields.insert(
                            0,
                            Field {
                                name: "id".to_owned(),
                                column: Some(Name::plain("id")),
                                ty: s.args.last().cloned().unwrap_or_default(),
                                source: id.0,
                                kind: "value",
                                id: true,
                                at: c.at,
                                ..Field::default()
                            },
                        );
                    }
                }
                "Any" | "Serializable" | "Persistable" | "Comparable" | "Object" | "Cloneable" => {}
                _ if c.kind == "class" && s.name.starts_with("Abstract")
                    || s.name.starts_with("Base") =>
                {
                    e.notes.push(format!(
                        "`{}` is of a library: columns it may add are not known",
                        s.name
                    ));
                }
                _ => {}
            }
        }
        if c.ann(&["SecondaryTable", "SecondaryTables"]).is_some() {
            e.notes
                .push("What is kept in a second table is left out".to_owned());
        }
        // Spring Data's own `@Id` may be left out where the name says it.
        if plain
            && !fields.iter().any(|f| f.id)
            && let Some(f) = fields.iter_mut().find(|f| f.name == "id")
        {
            f.id = true;
        }
        e.indexes = c
            .ann(&["Table"])
            .and_then(|a| a.arg(&["indexes"]))
            .map(|a| {
                nested(&a.raw, "Index")
                    .into_iter()
                    .filter_map(|i| {
                        let columns = inside(i, "columnList")?
                            .split(',')
                            .filter_map(|c| c.split_whitespace().next())
                            .map(|c| w.naming.of(&unquoted(c)).text)
                            .collect();
                        Some(Index {
                            columns,
                            unique: inside(i, "unique").as_deref() == Some("true"),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        e.fields = fields;
        Some(e)
    }

    /// The column that tells the kinds of one table apart, and the values that
    /// mean this one or one below it.
    fn kinds(&self, id: ClassId, root: ClassId, w: &Ways) -> Option<(Name, Vec<String>)> {
        let c = self.class(root)?;
        let column = c
            .ann(&["DiscriminatorColumn"])
            .and_then(|a| a.text(&["name"]))
            .map_or(Name::plain("DTYPE"), |(t, _)| unquoted(t));
        let number = c
            .ann(&["DiscriminatorColumn"])
            .and_then(|a| a.arg(&["discriminatorType"]))
            .is_some_and(|a| a.raw.ends_with("INTEGER"));
        let mut values = Vec::new();
        for (i, s) in self.sources.iter().enumerate() {
            for (j, k) in s.facts.classes.iter().enumerate() {
                let is = (i, j) == id
                    || k.ann(&["Entity"]).is_some() && self.above((i, j)).0.contains(&id);
                if !is || k.mods.is_abstract {
                    continue;
                }
                let v = k
                    .ann(&["DiscriminatorValue"])
                    .and_then(|a| a.text(&["value"]))
                    .map_or(k.simple(), |(t, _)| t);
                values.push(if number {
                    v.to_owned()
                } else {
                    format!("'{}'", v.replace('\'', "''"))
                });
            }
        }
        (!values.is_empty()).then(|| (w.naming.of(&column), values))
    }

    /// The key of an entity: properties with their columns.
    fn key_of_entity(&self, id: ClassId, depth: usize) -> Vec<Name> {
        self.entity_within(id, depth + 1)
            .map(|e| e.key().filter_map(|f| f.column.clone()).collect())
            .unwrap_or_default()
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn add_field(
        &self,
        p: &Prop,
        source: usize,
        table: usize,
        lead: &str,
        over: &Over,
        me: &Whose<'_>,
        out: &mut Vec<Field>,
    ) {
        let (plain, w) = (me.plain, me.w);
        let ann = |names: &[&str]| find(&p.anns, names);
        if ann(&["Transient"]).is_some() || lead.len() > 200 {
            return;
        }
        let name = format!("{lead}{}", p.name);
        let of = |n: &Name| {
            if plain {
                Naming::Snake(true).of(n)
            } else {
                w.naming.of(n)
            }
        };
        let column = ann(&["Column"]);
        let id = ann(&["Id", "EmbeddedId"]).is_some()
            || !lead.is_empty()
                && out
                    .iter()
                    .any(|f| f.id && lead.strip_suffix('.') == Some(f.name.as_str()));
        let mut f = Field {
            name: name.clone(),
            ty: p.ty.clone(),
            source,
            kind: "value",
            id,
            table,
            at: p.at,
            required: id
                || ann(&["NotNull", "NotBlank", "NotEmpty"]).is_some()
                || column.is_some_and(|a| a.says("nullable", "false"))
                || matches!(
                    p.ty.name.as_str(),
                    "int" | "long" | "short" | "byte" | "boolean" | "double" | "float" | "char"
                ),
            unique: column.is_some_and(|a| a.says("unique", "true")),
            length: number(column, "length"),
            precision: number(column, "precision"),
            scale: number(column, "scale"),
            definition: column
                .and_then(|a| a.text(&["columnDefinition"]))
                .map(|(t, _)| t.to_owned()),
            large: ann(&["Lob"]).is_some(),
            generated: generated(&p.anns, &p.ty.name),
            converted: ann(&["Convert", "Type", "JdbcTypeCode", "JavaType"]).is_some(),
            ..Field::default()
        };
        if ann(&["Formula"]).is_some() {
            f.kind = "formula";
            out.push(f);
            return;
        }
        let many = MANY.contains(&p.ty.name.as_str());
        let other = if many { p.ty.args.last() } else { Some(&p.ty) };
        let class = other.and_then(|t| self.resolve(source, &t.full));
        // An embedded class: its columns are here.
        let embedded = ann(&["Embedded", "EmbeddedId"]).is_some()
            || class
                .and_then(|c| self.class(c))
                .is_some_and(|c| c.ann(&["Embeddable"]).is_some());
        if embedded && !many && ann(&["ElementCollection"]).is_none() {
            let Some((cid, c)) = class.and_then(|i| Some((i, self.class(i)?))) else {
                return;
            };
            f.kind = "embedded";
            f.to = Some(cid);
            out.push(f);
            let mut over = over.below(&p.name);
            over.add(p.anns.iter());
            if plain && let Some(a) = ann(&["Embedded"]) {
                over.prefix
                    .push_str(a.text(&["prefix"]).map_or("", |x| x.0));
            }
            for q in self.props(cid, c) {
                self.add_field(&q, cid.0, table, &format!("{name}."), &over, me, out);
            }
            return;
        }
        let relation = p.anns.iter().find(|a| {
            matches!(
                a.name.as_str(),
                "ManyToOne" | "OneToOne" | "OneToMany" | "ManyToMany"
            )
        });
        if let Some(a) = relation {
            let to = a
                .arg(&["targetEntity"])
                .and_then(|t| {
                    let n = t.raw.trim_end_matches(".class").trim_end_matches("::class");
                    self.resolve(source, n)
                })
                .or(class);
            f.to = to;
            f.kind = if a.name.ends_with("ToMany") {
                "many"
            } else {
                "one"
            };
            if a.says("optional", "false") {
                f.required = true;
            }
            f.join = self.join_of(p, a, to, out, over, me);
            if let Join::Here(on) = &f.join {
                if let [(c, _)] = on.as_slice() {
                    f.column = Some(c.clone());
                }
                if let Some(j) = ann(&["JoinColumn"]) {
                    f.required |= j.says("nullable", "false");
                    f.unique = j.says("unique", "true");
                }
                f.unique |= a.name == "OneToOne";
            }
            out.push(f);
            return;
        }
        if ann(&["ElementCollection"]).is_some() {
            let t = ann(&["CollectionTable"]);
            let own = self.class(me.id).map_or("", Class::simple);
            let table = t.and_then(|a| a.text(&["name"])).map_or_else(
                || Name::plain(format!("{own}_{}", p.name)),
                |x| unquoted(x.0),
            );
            let mine = pairs(t.and_then(|a| a.arg(&["joinColumns"])))
                .into_iter()
                .map(|(c, r)| (c, r.unwrap_or_default()))
                .collect::<Vec<_>>();
            f.kind = "values";
            f.to = class.filter(|_| embedded);
            f.column = Some(of(&column
                .and_then(|a| a.text(&["name"]))
                .map_or_else(|| Name::plain(&p.name), |x| unquoted(x.0))));
            f.join = Join::Values(
                of(&table),
                mine.into_iter().map(|(a, b)| (of(&a), of(&b))).collect(),
            );
            out.push(f);
            return;
        }
        // Spring Data JDBC: another class of ours is a table of its own.
        if plain
            && class
                .and_then(|c| self.class(c))
                .is_some_and(|c| c.kind == "class" && ann(&["Column"]).is_none())
        {
            return;
        }
        if let Some(c) = class
            .and_then(|c| self.class(c))
            .filter(|c| c.kind == "enum")
        {
            f.constants.clone_from(&c.constants);
            f.stored = if f.converted {
                ""
            } else if plain
                || ann(&["Enumerated"])
                    .is_some_and(|a| a.args.iter().any(|x| x.raw.ends_with("STRING")))
            {
                "name"
            } else {
                "number"
            };
        }
        let written = over
            .column(&p.name)
            .or_else(|| {
                column
                    .and_then(|a| a.text(if plain { &["value"] } else { &["name"] }))
                    .map(|x| x.0.to_owned())
            })
            .filter(|n| !n.is_empty());
        let mut n = match &written {
            Some(n) if plain => unquoted(n),
            Some(n) => of(&unquoted(n)),
            None => of(&Name::plain(&p.name)),
        };
        if !over.prefix.is_empty() {
            n.text = format!("{}{}", over.prefix, n.text);
        }
        f.column = Some(n);
        out.push(f);
    }

    /// How a relation finds its rows.
    #[allow(clippy::too_many_arguments)]
    fn join_of(
        &self,
        p: &Prop,
        a: &Ann,
        to: Option<ClassId>,
        before: &[Field],
        over: &Over,
        me: &Whose<'_>,
    ) -> Join {
        let (w, depth) = (me.w, me.depth);
        if let Some((m, _)) = a.text(&["mappedBy"]).filter(|m| !m.0.is_empty()) {
            return Join::Mapped(m.to_owned());
        }
        let of = |n: &Name| w.naming.of(n);
        let theirs = || {
            let k = to.map(|t| self.key_of_entity(t, depth)).unwrap_or_default();
            if k.is_empty() {
                vec![Name::plain("id")]
            } else {
                k
            }
        };
        // Its own key may come after it in the class.
        let mine = || {
            let k: Vec<Name> = before
                .iter()
                .filter(|f| f.id)
                .filter_map(|f| f.column.clone())
                .collect();
            if k.is_empty() {
                vec![Name::plain("id")]
            } else {
                k
            }
        };
        let written: Vec<(Name, Option<Name>)> = p
            .anns
            .iter()
            .filter(|a| a.name == "JoinColumn")
            .map(|a| {
                let one = |n: &str| {
                    a.text(&[n])
                        .map(|x| unquoted(x.0))
                        .filter(|x| !x.text.is_empty())
                };
                (one("name").unwrap_or_default(), one("referencedColumnName"))
            })
            .chain(
                p.anns
                    .iter()
                    .filter(|a| a.name == "JoinColumns")
                    .flat_map(|a| pairs(a.args.first())),
            )
            .collect();
        // What a name is when none is written, for each column it leads to.
        let fill = |written: Vec<(Name, Option<Name>)>, lead: &str, keys: Vec<Name>| {
            if written.is_empty() {
                return keys
                    .into_iter()
                    .map(|k| (of(&Name::plain(format!("{lead}_{}", k.text))), k))
                    .collect::<Vec<_>>();
            }
            let n = written.len();
            written
                .into_iter()
                .enumerate()
                .map(|(i, (c, r))| {
                    let r = r.map(|r| of(&r)).unwrap_or_else(|| {
                        keys.get(if n == keys.len() { i } else { 0 })
                            .cloned()
                            .unwrap_or_else(|| Name::plain("id"))
                    });
                    let c = if c.text.is_empty() {
                        Name::plain(format!("{lead}_{}", r.text))
                    } else {
                        c
                    };
                    (of(&c), r)
                })
                .collect()
        };
        let to_one = a.name.ends_with("ToOne");
        if to_one && find(&p.anns, &["JoinTable"]).is_none() {
            // `@MapsId` and `@PrimaryKeyJoinColumn`: the key is the relation.
            if find(&p.anns, &["PrimaryKeyJoinColumn"]).is_some() {
                return Join::Here(mine().into_iter().zip(theirs()).collect());
            }
            let written = match over.column(&p.name) {
                Some(c) => vec![(unquoted(&c), None)],
                None => written,
            };
            return Join::Here(fill(written, &p.name, theirs()));
        }
        if a.name == "OneToMany" && !written.is_empty() {
            return Join::There(fill(written, &p.name, mine()));
        }
        // A table between.
        let t = find(&p.anns, &["JoinTable"]);
        let own = self.class(me.id);
        let table = t
            .and_then(|a| a.text(&["name"]))
            .map(|x| unquoted(x.0))
            .filter(|n| !n.text.is_empty())
            .unwrap_or_else(|| {
                let own = own.map_or_else(String::new, |c| self.table_of(me.id, c, w).0.text);
                Name::plain(format!("{own}_{}", p.name))
            });
        // The other side's property names the column, else this entity.
        let back = to.and_then(|t| {
            let c = self.class(t)?;
            self.props(t, c)
                .into_iter()
                .find(|q| {
                    q.anns.iter().any(|a| {
                        a.name == "ManyToMany"
                            && a.text(&["mappedBy"]).is_some_and(|m| m.0 == p.name)
                    })
                })
                .map(|q| q.name)
        });
        let lead = back.unwrap_or_else(|| own.map_or_else(String::new, |c| c.simple().to_owned()));
        let list = |n: &str| pairs(t.and_then(|a| a.arg(&[n])));
        Join::Between(
            of(&table),
            fill(list("joinColumns"), &lead, mine()),
            fill(list("inverseJoinColumns"), &p.name, theirs()),
        )
    }

    /// The entity whose class a place is in, or whose name it is on.
    #[must_use]
    pub fn entity_at(&self, path: &str, line: u32) -> Option<ClassId> {
        let i = self.sources.iter().position(|s| s.path == path)?;
        let s = self.sources.get(i)?;
        let j = s.facts.classes.iter().rposition(|c| c.at.line <= line)?;
        (0..=j).rev().map(|j| (i, j)).find(|id| self.is_entity(*id))
    }

    /// A type in words, with what a column of it would be.
    #[must_use]
    pub fn say_type(&self, f: &Field) -> String {
        if f.kind == "embedded" {
            return f.ty.name.clone();
        }
        shown(&f.ty)
    }
}

/// Columns of a list of `@JoinColumn`: the name, and the one it leads to.
fn pairs(a: Option<&Arg>) -> Vec<(Name, Option<Name>)> {
    let Some(a) = a else { return Vec::new() };
    nested(&a.raw, "JoinColumn")
        .into_iter()
        .map(|j| {
            (
                inside(j, "name").map(|n| unquoted(&n)).unwrap_or_default(),
                inside(j, "referencedColumnName").map(|n| unquoted(&n)),
            )
        })
        .collect()
}

/// Columns that a place names anew for what it embeds or extends.
#[derive(Debug, Clone, Default)]
struct Over {
    columns: Vec<(String, String)>,
    prefix: String,
}

impl Over {
    fn of<'a>(anns: impl Iterator<Item = &'a Ann>) -> Self {
        let mut o = Self::default();
        o.add(anns);
        o
    }

    fn add<'a>(&mut self, anns: impl Iterator<Item = &'a Ann>) {
        for a in anns {
            let one = |raw: &str| {
                Some((
                    inside(raw, "name")?,
                    nested(raw, "Column")
                        .first()
                        .or(nested(raw, "JoinColumn").first())
                        .and_then(|c| inside(c, "name"))?,
                ))
            };
            match a.name.as_str() {
                "AttributeOverride" | "AssociationOverride" => {
                    let name = a.text(&["name"]).map(|x| x.0.to_owned());
                    let column = a
                        .arg(&["column", "joinColumns"])
                        .and_then(|c| inside(&c.raw, "name"));
                    self.columns.extend(name.zip(column));
                }
                "AttributeOverrides" | "AssociationOverrides" => {
                    for x in &a.args {
                        let raw = &x.raw;
                        self.columns.extend(
                            nested(raw, "AttributeOverride")
                                .into_iter()
                                .chain(nested(raw, "AssociationOverride"))
                                .filter_map(one),
                        );
                    }
                }
                _ => {}
            }
        }
    }

    fn below(&self, prop: &str) -> Self {
        Self {
            columns: self
                .columns
                .iter()
                .filter_map(|(n, c)| {
                    Some((
                        n.strip_prefix(prop)?.strip_prefix('.')?.to_owned(),
                        c.clone(),
                    ))
                })
                .collect(),
            prefix: self.prefix.clone(),
        }
    }

    fn column(&self, prop: &str) -> Option<String> {
        self.columns
            .iter()
            .rev()
            .find(|(n, _)| n == prop)
            .map(|x| x.1.clone())
    }
}
