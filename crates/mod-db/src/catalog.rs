//! What a database has besides its tables: routines, sequences, triggers,
//! types, and what belongs to one table. JDBC knows little of it, so each
//! database is asked in its own way, always with statements that only read.

/// A name inside a statement, as a text.
fn text(engine: &str, s: &str) -> String {
    let s = if matches!(engine, "mysql" | "mariadb") {
        s.replace('\\', "\\\\")
    } else {
        s.to_owned()
    };
    format!("'{}'", s.replace('\'', "''"))
}

/// A name of MySQL inside a statement, as a name.
fn tick(s: &str) -> String {
    format!("`{}`", s.replace('`', "``"))
}

/// Questions about everything but tables. Each gives rows of: schema, kind,
/// name, the table it belongs to, words about it, and its key.
#[must_use]
pub fn objects(engine: &str) -> Vec<String> {
    match engine {
        "postgresql" => {
            let own = "n.nspname !~ '^pg_' and n.nspname <> 'information_schema'";
            // What an extension brought is the extension's, not of the project.
            let free = |of: &str, class: &str| {
                format!(
                    "not exists (select 1 from pg_depend x where x.classid = '{class}'::regclass and x.objid = {of}.oid and x.deptype = 'e')"
                )
            };
            vec![
                format!(
                    "select n.nspname, case p.prokind when 'p' then 'procedure' when 'a' then 'aggregate' else 'function' end, p.proname, null, '(' || pg_get_function_identity_arguments(p.oid) || ')' || coalesce(' ' || pg_get_function_result(p.oid), ''), p.oid::text from pg_proc p join pg_namespace n on n.oid = p.pronamespace where {own} and {} order by 1, 3, 5",
                    free("p", "pg_proc")
                ),
                format!(
                    "select n.nspname, 'sequence', c.relname, null, coalesce((select t.relname || '.' || a.attname from pg_depend d join pg_class t on t.oid = d.refobjid join pg_attribute a on a.attrelid = t.oid and a.attnum = d.refobjsubid where d.classid = 'pg_class'::regclass and d.objid = c.oid and d.refclassid = 'pg_class'::regclass and d.deptype in ('a', 'i') limit 1), ''), c.oid::text from pg_class c join pg_namespace n on n.oid = c.relnamespace where c.relkind = 'S' and {own} order by 1, 3"
                ),
                format!(
                    "select n.nspname, 'trigger', t.tgname, c.relname, 'on ' || c.relname || case t.tgenabled when 'D' then ', off' else '' end, t.oid::text from pg_trigger t join pg_class c on c.oid = t.tgrelid join pg_namespace n on n.oid = c.relnamespace where not t.tgisinternal and {own} order by 1, 3, 4"
                ),
                format!(
                    "select n.nspname, 'type', t.typname, null, case t.typtype when 'e' then 'enum: ' || coalesce((select string_agg(e.enumlabel, ', ' order by e.enumsortorder) from pg_enum e where e.enumtypid = t.oid), '') when 'd' then 'domain: ' || format_type(t.typbasetype, t.typtypmod) when 'r' then 'range' else 'composite' end, t.oid::text from pg_type t join pg_namespace n on n.oid = t.typnamespace left join pg_class c on c.oid = t.typrelid where {own} and (t.typtype in ('e', 'd', 'r') or (t.typtype = 'c' and c.relkind = 'c')) and {} order by 1, 3",
                    free("t", "pg_type")
                ),
            ]
        }
        "mysql" | "mariadb" => {
            let own = |c: &str| {
                format!("{c} not in ('mysql', 'sys', 'information_schema', 'performance_schema')")
            };
            vec![
                format!(
                    "select routine_schema, lower(routine_type), routine_name, null, coalesce(dtd_identifier, ''), '' from information_schema.routines where {} order by 1, 3",
                    own("routine_schema")
                ),
                format!(
                    "select trigger_schema, 'trigger', trigger_name, event_object_table, concat(lower(action_timing), ' ', lower(event_manipulation), ' on ', event_object_table), '' from information_schema.triggers where {} order by 1, 3",
                    own("trigger_schema")
                ),
                format!(
                    "select event_schema, 'event', event_name, null, lower(status), '' from information_schema.events where {} order by 1, 3",
                    own("event_schema")
                ),
            ]
        }
        "oracle" => {
            // Oracle's own users are many; since 12c each says that it is one.
            let own = "in (select username from all_users where oracle_maintained = 'N')";
            vec![
                format!(
                    "select owner, lower(object_type), object_name, null, case status when 'VALID' then '' else 'not valid' end, '' from all_objects where object_type in ('PROCEDURE', 'FUNCTION', 'PACKAGE', 'TYPE') and owner {own} order by 1, 3"
                ),
                format!(
                    "select sequence_owner, 'sequence', sequence_name, null, '', '' from all_sequences where sequence_owner {own} order by 1, 3"
                ),
                format!(
                    "select owner, 'trigger', trigger_name, table_name, 'on ' || table_name || case status when 'ENABLED' then '' else ', off' end, '' from all_triggers where owner {own} order by 1, 3"
                ),
            ]
        }
        "sqlserver" => vec![
            "select s.name, case when o.type in ('P', 'PC') then 'procedure' when o.type = 'SO' then 'sequence' when o.type = 'TR' then 'trigger' else 'function' end, o.name, p.name, case when o.type = 'TR' then 'on ' + p.name else '' end, cast(o.object_id as varchar(20)) from sys.objects o join sys.schemas s on s.schema_id = o.schema_id left join sys.objects p on p.object_id = o.parent_object_id where o.is_ms_shipped = 0 and o.type in ('P', 'PC', 'FN', 'IF', 'TF', 'FS', 'FT', 'SO', 'TR') order by 1, 3".to_owned(),
            "select s.name, 'type', t.name, null, case when t.is_table_type = 1 then 'table' else '' end, '' from sys.types t join sys.schemas s on s.schema_id = t.schema_id where t.is_user_defined = 1 order by 1, 3".to_owned(),
        ],
        "h2" => {
            let own = |c: &str| format!("{c} <> 'INFORMATION_SCHEMA'");
            vec![
                format!(
                    "select routine_schema, lower(routine_type), routine_name, null, coalesce(data_type, ''), specific_name from information_schema.routines where {} order by 1, 3",
                    own("routine_schema")
                ),
                format!(
                    "select sequence_schema, 'sequence', sequence_name, null, '', '' from information_schema.sequences where {} order by 1, 3",
                    own("sequence_schema")
                ),
                format!(
                    "select trigger_schema, 'trigger', trigger_name, event_object_table, lower(action_timing) || ' ' || lower(event_manipulation) || ' on ' || event_object_table, '' from information_schema.triggers where {} order by 1, 3",
                    own("trigger_schema")
                ),
                format!(
                    "select domain_schema, 'type', domain_name, null, 'domain: ' || data_type, '' from information_schema.domains where {} order by 1, 3",
                    own("domain_schema")
                ),
            ]
        }
        "hsqldb" => vec![
            "select routine_schema, lower(routine_type), routine_name, null, coalesce(data_type, ''), specific_name from information_schema.routines where routine_schema not in ('INFORMATION_SCHEMA', 'SYSTEM_LOBS') order by 1, 3".to_owned(),
            "select sequence_schema, 'sequence', sequence_name, null, '', '' from information_schema.sequences where sequence_schema not in ('INFORMATION_SCHEMA', 'SYSTEM_LOBS') order by 1, 3".to_owned(),
            "select trigger_schema, 'trigger', trigger_name, event_object_table, 'on ' || event_object_table, '' from information_schema.triggers order by 1, 3".to_owned(),
        ],
        "db2" => vec![
            "select rtrim(routineschema), case routinetype when 'P' then 'procedure' else 'function' end, routinename, cast(null as varchar(1)), '', specificname from syscat.routines where routineschema not like 'SYS%' and routineschema <> 'SQLJ' order by 1, 3".to_owned(),
            "select rtrim(seqschema), 'sequence', seqname, cast(null as varchar(1)), '', '' from syscat.sequences where seqschema not like 'SYS%' and seqtype = 'S' order by 1, 3".to_owned(),
            "select rtrim(trigschema), 'trigger', trigname, tabname, 'on ' || tabname, '' from syscat.triggers where trigschema not like 'SYS%' order by 1, 3".to_owned(),
        ],
        "sqlite" => vec![
            "select null, 'trigger', name, tbl_name, 'on ' || tbl_name, '' from sqlite_master where type = 'trigger' order by 3".to_owned(),
        ],
        _ => Vec::new(),
    }
}

/// What a table has that JDBC does not say.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Parts {
    /// Rows of: name, kind, its text.
    pub constraints: Option<String>,
    /// Rows of: name, words about it, its statement.
    pub triggers: Option<String>,
    /// The first value: the statement of the view, or of the table where the
    /// database keeps it.
    pub made: Option<String>,
}

/// Questions about one table or view.
#[must_use]
pub fn parts(engine: &str, schema: &str, table: &str, view: bool) -> Parts {
    let (s, t) = (text(engine, schema), text(engine, table));
    let some = |q: String| Some(q);
    match engine {
        "postgresql" => {
            let of = format!(
                "(select c.oid from pg_class c join pg_namespace n on n.oid = c.relnamespace where n.nspname = {s} and c.relname = {t})"
            );
            Parts {
                constraints: some(format!(
                    "select conname, case contype when 'p' then 'primary key' when 'u' then 'unique' when 'f' then 'foreign key' when 'c' then 'check' when 'x' then 'exclude' when 'n' then 'not null' else 'trigger' end, pg_get_constraintdef(oid, true) from pg_constraint where conrelid = {of} order by position(contype::text in 'pufcxnt'), conname"
                )),
                triggers: some(format!(
                    "select t.tgname, p.proname || '()' || case t.tgenabled when 'D' then ', off' else '' end, pg_get_triggerdef(t.oid, true) from pg_trigger t join pg_proc p on p.oid = t.tgfoid where t.tgrelid = {of} and not t.tgisinternal order by 1"
                )),
                made: view.then(|| {
                    format!(
                        "select 'create ' || case c.relkind when 'm' then 'materialized view ' else 'view ' end || quote_ident({s}) || '.' || quote_ident({t}) || E' as\\n' || pg_get_viewdef(c.oid, true) from pg_class c where c.oid = {of}"
                    )
                }),
            }
        }
        "mysql" | "mariadb" => Parts {
            constraints: some(format!(
                "select c.constraint_name, lower(c.constraint_type), coalesce(group_concat(k.column_name order by k.ordinal_position separator ', '), '') from information_schema.table_constraints c left join information_schema.key_column_usage k on k.constraint_schema = c.constraint_schema and k.constraint_name = c.constraint_name and k.table_name = c.table_name where c.table_schema = {s} and c.table_name = {t} group by c.constraint_name, c.constraint_type order by c.constraint_type desc, c.constraint_name"
            )),
            triggers: some(format!(
                "select trigger_name, concat(lower(action_timing), ' ', lower(event_manipulation)), action_statement from information_schema.triggers where event_object_schema = {s} and event_object_table = {t} order by 1"
            )),
            made: some(if view {
                format!(
                    "select concat('create view ', {t}, ' as\\n', view_definition) from information_schema.views where table_schema = {s} and table_name = {t}"
                )
            } else {
                format!("show create table {}.{}", tick(schema), tick(table))
            }),
        },
        "oracle" => Parts {
            constraints: some(format!(
                "select c.constraint_name, case c.constraint_type when 'P' then 'primary key' when 'U' then 'unique' when 'R' then 'foreign key' when 'C' then 'check' else c.constraint_type end, case c.constraint_type when 'C' then c.search_condition_vc else (select listagg(k.column_name, ', ') within group (order by k.position) from all_cons_columns k where k.owner = c.owner and k.constraint_name = c.constraint_name) end from all_constraints c where c.owner = {s} and c.table_name = {t} order by 2 desc, 1"
            )),
            triggers: some(format!(
                "select trigger_name, lower(trigger_type) || ' ' || lower(triggering_event), trigger_body from all_triggers where table_owner = {s} and table_name = {t} order by 1"
            )),
            made: view.then(|| {
                format!("select text from all_views where owner = {s} and view_name = {t}")
            }),
        },
        "sqlserver" => {
            let of = format!(
                "(select o.object_id from sys.objects o join sys.schemas s on s.schema_id = o.schema_id where s.name = {s} and o.name = {t})"
            );
            Parts {
                constraints: some(format!(
                    "select o.name, case o.type when 'PK' then 'primary key' when 'UQ' then 'unique' when 'F' then 'foreign key' when 'C' then 'check' else 'default' end, coalesce(c.definition, d.definition, '') from sys.objects o left join sys.check_constraints c on c.object_id = o.object_id left join sys.default_constraints d on d.object_id = o.object_id where o.parent_object_id = {of} and o.type in ('PK', 'UQ', 'F', 'C', 'D') order by 2 desc, 1"
                )),
                triggers: some(format!(
                    "select t.name, case t.is_disabled when 1 then 'off' else '' end, m.definition from sys.triggers t left join sys.sql_modules m on m.object_id = t.object_id where t.parent_id = {of} order by 1"
                )),
                made: view.then(|| {
                    format!("select definition from sys.sql_modules where object_id = {of}")
                }),
            }
        }
        "h2" | "hsqldb" => Parts {
            constraints: some(format!(
                "select c.constraint_name, lower(c.constraint_type), coalesce((select k.check_clause from information_schema.check_constraints k where k.constraint_schema = c.constraint_schema and k.constraint_name = c.constraint_name), '') from information_schema.table_constraints c where c.table_schema = {s} and c.table_name = {t} order by 2 desc, 1"
            )),
            triggers: some(format!(
                "select trigger_name, lower(action_timing) || ' ' || lower(event_manipulation), {} from information_schema.triggers where event_object_schema = {s} and event_object_table = {t} order by 1",
                if engine == "h2" { "java_class" } else { "action_statement" }
            )),
            made: view.then(|| {
                format!(
                    "select 'create view ' || {t} || ' as ' || view_definition from information_schema.views where table_schema = {s} and table_name = {t}"
                )
            }),
        },
        "db2" => Parts {
            constraints: some(format!(
                "select constname, case type when 'P' then 'primary key' when 'U' then 'unique' when 'F' then 'foreign key' else 'check' end, '' from syscat.tabconst where tabschema = {s} and tabname = {t} order by 2 desc, 1"
            )),
            triggers: some(format!(
                "select trigname, '', text from syscat.triggers where tabschema = {s} and tabname = {t} order by 1"
            )),
            made: view.then(|| {
                format!("select text from syscat.views where viewschema = {s} and viewname = {t}")
            }),
        },
        "sqlite" => Parts {
            constraints: None,
            triggers: some(format!(
                "select name, '', sql from sqlite_master where type = 'trigger' and tbl_name = {t} order by 1"
            )),
            made: some(format!(
                "select sql from sqlite_master where type in ('table', 'view') and name = {t}"
            )),
        },
        _ => Parts::default(),
    }
}

/// One routine, sequence, trigger or type.
#[derive(Debug, Clone, Copy)]
pub struct Object<'a> {
    pub schema: &'a str,
    pub kind: &'a str,
    pub name: &'a str,
    /// The table of a trigger.
    pub of: &'a str,
    /// The sixth value of [`objects`].
    pub key: &'a str,
}

/// How one object is looked at.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// Rows of: name, in or out, type, default.
    pub parameters: Option<String>,
    /// One row; the names of its columns say what the values are.
    pub facts: Option<String>,
    /// The statement: this column of every row, one after another.
    pub made: Option<(String, usize)>,
}

/// Questions about one object.
///
/// # Errors
/// The key is not one this database gives.
pub fn look(engine: &str, o: Object<'_>) -> Result<Look, String> {
    let (s, n) = (text(engine, o.schema), text(engine, o.name));
    let routine = matches!(o.kind, "function" | "procedure" | "aggregate");
    let numbered = matches!(engine, "postgresql")
        || (engine == "sqlserver" && !matches!(o.kind, "type" | "sequence"));
    if numbered && (o.key.is_empty() || !o.key.bytes().all(|b| b.is_ascii_digit())) {
        return Err("this object has no number; read the list again".into());
    }
    let key = o.key;
    let mut l = Look::default();
    match engine {
        "postgresql" => match o.kind {
            "function" | "procedure" | "aggregate" => {
                l.parameters = Some(format!(
                    "select coalesce(p.proargnames[a.i], ''), case p.proargmodes[a.i] when 'o' then 'out' when 'b' then 'in and out' when 'v' then 'in, any number' when 't' then 'column' else 'in' end, format_type(a.t, null), coalesce(case when p.proargmodes is null then pg_get_function_arg_default(p.oid, a.i::int) end, '') from pg_proc p, unnest(coalesce(p.proallargtypes, p.proargtypes::oid[])) with ordinality a(t, i) where p.oid = {key} order by a.i"
                ));
                l.facts = Some(format!(
                    "select pg_get_function_result(p.oid) as \"Gives\", l.lanname as \"Language\", case p.provolatile when 'i' then 'immutable' when 's' then 'stable' else 'volatile' end as \"May change data\", case when p.prosecdef then 'its owner' else 'who calls it' end as \"Runs as\", pg_get_userbyid(p.proowner) as \"Owner\", obj_description(p.oid, 'pg_proc') as \"Note\" from pg_proc p join pg_language l on l.oid = p.prolang where p.oid = {key}"
                ));
                if o.kind != "aggregate" {
                    l.made = Some((format!("select pg_get_functiondef({key})"), 0));
                }
            }
            "trigger" => {
                l.facts = Some(format!(
                    "select c.relname as \"Table\", p.proname as \"Calls\", case t.tgenabled when 'D' then 'no' else 'yes' end as \"On\" from pg_trigger t join pg_class c on c.oid = t.tgrelid join pg_proc p on p.oid = t.tgfoid where t.oid = {key}"
                ));
                l.made = Some((
                    format!(
                        "select pg_get_triggerdef(t.oid, true) || E';\\n\\n' || pg_get_functiondef(t.tgfoid) from pg_trigger t join pg_proc p on p.oid = t.tgfoid join pg_language l on l.oid = p.prolang where t.oid = {key} and l.lanname not in ('c', 'internal') union all select pg_get_triggerdef(t.oid, true) from pg_trigger t join pg_proc p on p.oid = t.tgfoid join pg_language l on l.oid = p.prolang where t.oid = {key} and l.lanname in ('c', 'internal')"
                    ),
                    0,
                ));
            }
            "sequence" => {
                l.facts = Some(format!(
                    "select last_value as \"Last value\", start_value as \"Begins at\", increment_by as \"Step\", min_value as \"Least\", max_value as \"Most\", case when cycle then 'yes' else 'no' end as \"Begins again\", cache_size as \"Kept ready\", data_type::text as \"Type\", sequenceowner as \"Owner\" from pg_sequences where schemaname = {s} and sequencename = {n}"
                ));
            }
            _ => {
                l.parameters = Some(format!(
                    "select a.attname, '', format_type(a.atttypid, a.atttypmod), '' from pg_type t join pg_attribute a on a.attrelid = t.typrelid where t.oid = {key} and t.typtype = 'c' and a.attnum > 0 and not a.attisdropped order by a.attnum"
                ));
                l.made = Some((
                    format!(
                        "select case t.typtype when 'e' then 'create type ' || {key}::regtype::text || E' as enum (\\n  ' || (select string_agg(quote_literal(e.enumlabel), E',\\n  ' order by e.enumsortorder) from pg_enum e where e.enumtypid = t.oid) || E'\\n)' when 'd' then 'create domain ' || {key}::regtype::text || ' as ' || format_type(t.typbasetype, t.typtypmod) || coalesce(' default ' || t.typdefault, '') || case when t.typnotnull then ' not null' else '' end || coalesce((select string_agg(E'\\n  constraint ' || quote_ident(c.conname) || ' ' || pg_get_constraintdef(c.oid), '') from pg_constraint c where c.contypid = t.oid and c.contype = 'c'), '') end from pg_type t where t.oid = {key}"
                    ),
                    0,
                ));
            }
        },
        "mysql" | "mariadb" => {
            let whole = format!("{}.{}", tick(o.schema), tick(o.name));
            if routine {
                l.parameters = Some(format!(
                    "select coalesce(parameter_name, ''), lower(coalesce(parameter_mode, 'gives')), dtd_identifier, '' from information_schema.parameters where specific_schema = {s} and specific_name = {n} and routine_type = {} order by ordinal_position",
                    text(engine, &o.kind.to_uppercase())
                ));
            }
            if matches!(o.kind, "function" | "procedure" | "trigger") {
                l.made = Some((format!("show create {} {whole}", o.kind), 2));
            } else if o.kind == "event" {
                l.made = Some((format!("show create event {whole}"), 3));
            }
        }
        "oracle" => {
            if routine {
                l.parameters = Some(format!(
                    "select coalesce(argument_name, ' '), lower(in_out), data_type, '' from all_arguments where owner = {s} and object_name = {n} and package_name is null order by position"
                ));
            }
            if o.kind == "sequence" {
                l.facts = Some(format!(
                    "select last_number as \"Last number\", increment_by as \"Step\", min_value as \"Least\", max_value as \"Most\", cache_size as \"Kept ready\" from all_sequences where sequence_owner = {s} and sequence_name = {n}"
                ));
            } else {
                l.made = Some((
                    format!(
                        "select text from all_source where owner = {s} and name = {n} order by type, line"
                    ),
                    0,
                ));
            }
        }
        "sqlserver" => match o.kind {
            "sequence" => {
                l.facts = Some(format!(
                    "select cast(q.current_value as varchar(40)) as \"Last value\", cast(q.start_value as varchar(40)) as \"Begins at\", cast(q.increment as varchar(40)) as \"Step\" from sys.sequences q join sys.schemas s on s.schema_id = q.schema_id where s.name = {s} and q.name = {n}"
                ));
            }
            "type" => {}
            _ => {
                if routine {
                    l.parameters = Some(format!(
                        "select name, case is_output when 1 then 'out' else 'in' end, type_name(user_type_id), '' from sys.parameters where object_id = {key} order by parameter_id"
                    ));
                }
                l.made = Some((
                    format!("select definition from sys.sql_modules where object_id = {key}"),
                    0,
                ));
            }
        },
        "h2" | "hsqldb" => match o.kind {
            "function" | "procedure" => {
                let k = text(engine, key);
                l.parameters = Some(format!(
                    "select coalesce(parameter_name, ''), lower(parameter_mode), data_type, '' from information_schema.parameters where specific_schema = {s} and specific_name = {k} order by ordinal_position"
                ));
                l.made = Some((
                    format!(
                        "select routine_definition from information_schema.routines where routine_schema = {s} and specific_name = {k}"
                    ),
                    0,
                ));
            }
            "sequence" => {
                l.facts = Some(if engine == "h2" {
                    format!(
                        "select base_value as \"Next value\", start_value as \"Begins at\", increment as \"Step\", minimum_value as \"Least\", maximum_value as \"Most\" from information_schema.sequences where sequence_schema = {s} and sequence_name = {n}"
                    )
                } else {
                    format!(
                        "select start_with as \"Begins at\", increment as \"Step\" from information_schema.sequences where sequence_schema = {s} and sequence_name = {n}"
                    )
                });
            }
            "trigger" => {
                l.facts = Some(format!(
                    "select event_object_table as \"Table\", lower(action_timing) as \"When\", lower(event_manipulation) as \"At\"{} from information_schema.triggers where trigger_schema = {s} and trigger_name = {n}",
                    if engine == "h2" {
                        ", java_class as \"Class\""
                    } else {
                        ""
                    }
                ));
            }
            _ => {}
        },
        "db2" => match o.kind {
            "trigger" => {
                l.made = Some((
                    format!(
                        "select text from syscat.triggers where trigschema = {s} and trigname = {n}"
                    ),
                    0,
                ));
            }
            "function" | "procedure" => {
                let k = text(engine, key);
                l.parameters = Some(format!(
                    "select coalesce(parmname, ''), case rowtype when 'P' then 'in' when 'O' then 'out' when 'B' then 'in and out' else 'gives' end, typename, '' from syscat.routineparms where routineschema = {s} and specificname = {k} order by ordinal"
                ));
                l.made = Some((
                    format!(
                        "select text from syscat.routines where routineschema = {s} and specificname = {k}"
                    ),
                    0,
                ));
            }
            _ => {}
        },
        "sqlite" => {
            l.made = Some((
                format!(
                    "select sql from sqlite_master where type = 'trigger' and name = {n} and tbl_name = {}",
                    text(engine, o.of)
                ),
                0,
            ));
        }
        _ => {}
    }
    Ok(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &[&str] = &[
        "postgresql",
        "mysql",
        "mariadb",
        "oracle",
        "sqlserver",
        "h2",
        "hsqldb",
        "db2",
        "sqlite",
        "derby",
    ];
    const KINDS: &[&str] = &[
        "function",
        "procedure",
        "trigger",
        "sequence",
        "type",
        "event",
    ];

    #[test]
    fn every_question_only_reads_whatever_the_names_are() {
        for e in ALL {
            let mut all = objects(e);
            for name in [
                "t",
                "o'; drop table x; --",
                "a\\'; drop table x; --",
                "`; drop table x; --",
            ] {
                for view in [true, false] {
                    let p = parts(e, name, name, view);
                    all.extend([p.constraints, p.triggers, p.made].into_iter().flatten());
                }
                for kind in KINDS {
                    let l = look(
                        e,
                        Object {
                            schema: name,
                            kind,
                            name,
                            of: name,
                            key: "7",
                        },
                    )
                    .unwrap();
                    all.extend(
                        [l.parameters, l.facts, l.made.map(|m| m.0)]
                            .into_iter()
                            .flatten(),
                    );
                }
            }
            for q in all {
                let n = crate::sql::split(&q, e).len();
                assert_eq!(n, 1, "{e}: {q}");
                assert!(
                    q.starts_with("select ") || q.starts_with("show "),
                    "{e}: {q}"
                );
            }
        }
    }

    #[test]
    fn a_number_is_a_number() {
        let o = |key| Object {
            schema: "s",
            kind: "function",
            name: "f",
            of: "",
            key,
        };
        assert!(look("postgresql", o("1); drop table x")).is_err());
        assert!(look("postgresql", o("")).is_err());
        assert!(look("mysql", o("")).is_ok());
    }
}
