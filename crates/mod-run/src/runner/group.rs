//! Service groups: containers and services that belong together, started,
//! stopped and shown as one. A service may be in several groups. Containers
//! come first and are ready before the services; a service waits only for
//! those it depends on, and one that fails takes down only what needs it.

use std::collections::BTreeSet;

use super::*;

/// Services of one compose file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Compose {
    /// The absolute path of the file.
    file: String,
    services: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    name: String,
    #[serde(default)]
    ws: String,
    /// Names of run profiles.
    #[serde(default)]
    runs: Vec<String>,
    /// Names of saved containers.
    #[serde(default)]
    containers: Vec<String>,
    #[serde(default)]
    compose: Vec<Compose>,
}

impl Group {
    fn validate(&self) -> R<()> {
        let n = self.name.trim();
        if n.is_empty() || n.chars().count() > 64 || n != self.name {
            return Err(fail("a group needs a name of at most 64 characters"));
        }
        if n.chars().any(|c| c.is_control() || c == '/') {
            return Err(fail(format!("group name `{n}`: no `/` and no line breaks")));
        }
        for c in &self.compose {
            if !Path::new(&c.file).is_absolute() {
                return Err(fail(format!("`{}` is not an absolute path", c.file)));
            }
            if c.services.is_empty() {
                return Err(fail(format!("choose the services of `{}`", c.file)));
            }
        }
        Ok(())
    }

    fn key(&self) -> String {
        key_of(&self.ws, &self.name)
    }

    fn has_containers(&self) -> bool {
        !self.containers.is_empty() || !self.compose.is_empty()
    }
}

/// What a group that starts is doing.
#[derive(Debug, Clone, Serialize)]
pub(super) struct Step {
    /// `containers`, `building` or `waiting`.
    doing: &'static str,
    /// The run it is about.
    run: Option<String>,
    #[serde(skip)]
    cancelled: bool,
}

/// Takes the step away however the start ends.
struct Doing<'a> {
    r: &'a Runner,
    ctx: &'a ModuleContext,
    key: String,
}

impl Drop for Doing<'_> {
    fn drop(&mut self) {
        lock(&self.r.groups).remove(&self.key);
        self.tell();
    }
}

impl Doing<'_> {
    fn tell(&self) {
        if let Err(e) = self
            .ctx
            .emit("run.group.step", json!({ "group": self.key }))
        {
            tracing::warn!(error = %e, "a group's step was not told");
        }
    }

    fn step(&self, doing: &'static str, run: Option<&str>) {
        if let Some(s) = lock(&self.r.groups).get_mut(&self.key) {
            s.doing = doing;
            s.run = run.map(str::to_owned);
        }
        self.tell();
    }

    fn cancelled(&self) -> bool {
        lock(&self.r.groups)
            .get(&self.key)
            .is_none_or(|s| s.cancelled)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupParams {
    group: String,
    #[serde(default)]
    ws: Option<String>,
    /// Start although it needs more memory than there is for runs.
    #[serde(default)]
    force: bool,
    /// Every service with a debug port.
    #[serde(default)]
    debug: bool,
    /// With `debug`: each waits for its debugger, which has to join it.
    #[serde(default)]
    suspend: bool,
}

fn parse(body: &str) -> R<Group> {
    serde_json::from_str(body).map_err(|e| fail(format!("stored group is unreadable: {e}")))
}

async fn saved(ctx: &ModuleContext) -> R<Vec<Group>> {
    ctx.query(
        "SELECT body FROM run_groups ORDER BY ws, name COLLATE NOCASE",
        Vec::new(),
    )
    .await?
    .iter()
    .filter_map(|r| r.get("body").and_then(Value::as_str))
    .map(parse)
    .collect()
}

/// A group that profiles name themselves (`group = "shop"`), never saved.
async fn implied(ctx: &ModuleContext, ws: &str, name: &str) -> R<Group> {
    let runs = ctx
        .query(
            "SELECT name FROM run_profiles WHERE ws = ?1 AND grp = ?2 ORDER BY name",
            vec![json!(ws), json!(name)],
        )
        .await?
        .iter()
        .filter_map(|r| r.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let containers = match ctx
        .invoke(
            "containers.profile.list",
            json!({ "ws": ws, "group": name }),
        )
        .await
    {
        Ok(v) => v["profiles"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["name"].as_str().map(str::to_owned))
            .collect(),
        Err(PluginError::UnknownCommand(_)) => Vec::new(),
        Err(e) => return Err(e),
    };
    Ok(Group {
        name: name.to_owned(),
        ws: ws.to_owned(),
        runs,
        containers,
        compose: Vec::new(),
    })
}

/// The group, and whether it is saved.
async fn load(ctx: &ModuleContext, g: &GroupParams) -> R<(Group, bool)> {
    let ws = g.ws.clone().unwrap_or_default();
    if let Some(x) = saved(ctx)
        .await?
        .into_iter()
        .find(|x| x.ws == ws && x.name == g.group)
    {
        return Ok((x, true));
    }
    let x = implied(ctx, &ws, &g.group).await?;
    if x.runs.is_empty() && x.containers.is_empty() {
        return Err(fail(format!("no profiles in group `{}`", g.group)));
    }
    Ok((x, false))
}

/// The names of the run settings in a group; none when there is no such group.
pub(super) async fn members(ctx: &ModuleContext, ws: &str, name: &str) -> R<Vec<String>> {
    if let Some(g) = saved(ctx)
        .await?
        .into_iter()
        .find(|g| g.ws == ws && g.name == name)
    {
        return Ok(g.runs);
    }
    Ok(implied(ctx, ws, name).await?.runs)
}

pub(super) async fn save(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        group: Group,
        /// The name it had.
        #[serde(default)]
        was: Option<String>,
    }
    let p: P = params(p)?;
    p.group.validate()?;
    let ws = &p.group.ws;
    let all = saved(ctx).await?;
    let known = |name: &str| all.iter().any(|x| &x.ws == ws && x.name == name);
    let was = p.was.filter(|w| *w != p.group.name);
    if was.is_some() && known(&p.group.name) {
        return Err(fail(format!("there is a group `{}` already", p.group.name)));
    }
    let seq = ctx
        .record("run.group.saved", ws_arg(ws), json!({ "group": p.group }))
        .await?;
    if let Some(was) = was {
        // Its settings keep the group's name: they move with it.
        if let Some(mut l) = layer(ctx, "group", &was).await? {
            l.name.clone_from(&p.group.name);
            ctx.record("run.layer.saved", None, json!({ "layer": l }))
                .await?;
            ctx.record(
                "run.layer.removed",
                None,
                json!({ "scope": "group", "name": was }),
            )
            .await?;
        }
        ctx.record(
            "run.group.removed",
            ws_arg(ws),
            json!({ "ws": ws, "name": was }),
        )
        .await?;
    }
    Ok(json!({ "saved": p.group.name, "seq": seq }))
}

pub(super) async fn remove(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: GroupParams = params(p)?;
    let ws = p.ws.unwrap_or_default();
    ctx.record(
        "run.group.removed",
        ws_arg(&ws),
        json!({ "ws": ws, "name": p.group }),
    )
    .await?;
    // A later group of this name starts afresh.
    if layer(ctx, "group", &p.group).await?.is_some() {
        ctx.record(
            "run.layer.removed",
            None,
            json!({ "scope": "group", "name": p.group }),
        )
        .await?;
    }
    Ok(json!({ "removed": p.group }))
}

/// What a start may take, by the caps it gets.
fn expected_mb(prof: &Profile) -> u64 {
    u64::from(jvm::projected_mb(prof, physical_mb()))
        + if prof.launch == Launch::BuildTool {
            BUILD_TOOL_MB
        } else {
            0
        }
}

fn is_alive(r: &Runner, ws: &str, name: &str) -> bool {
    r.run(&key_of(ws, name))
        .is_some_and(|run| lock(&run.st).status.alive())
}

/// The group's services with what they depend on, in the order they start.
/// Those that cannot be found come back as failures.
async fn ordered(ctx: &ModuleContext, g: &Group) -> R<(Vec<Profile>, Vec<Value>)> {
    let mut order: Vec<Profile> = Vec::new();
    let mut failed = Vec::new();
    for name in &g.runs {
        let t = Target {
            name: Some(name.clone()),
            ws: Some(g.ws.clone()),
            run: None,
        };
        let found = match resolve(ctx, &t).await {
            Ok((_, prof)) => start_order(ctx, &g.ws, prof).await,
            Err(e) => Err(e),
        };
        match found {
            Ok(list) => {
                for q in list {
                    if !order.iter().any(|o| o.name == q.name) {
                        order.push(q);
                    }
                }
            }
            Err(e) => failed.push(failure(&g.ws, name, &e)),
        }
    }
    Ok((order, failed))
}

fn failure(ws: &str, name: &str, e: &PluginError) -> Value {
    json!({ "run": key_of(ws, name), "error": e.to_string() })
}

pub(super) async fn list(r: &Runner, ctx: &ModuleContext) -> R<Value> {
    let mut all: Vec<(Group, bool)> = saved(ctx).await?.into_iter().map(|g| (g, true)).collect();
    let named = ctx
        .query(
            "SELECT DISTINCT ws, grp FROM run_profiles WHERE grp IS NOT NULL AND grp <> '' ORDER BY ws, grp",
            Vec::new(),
        )
        .await?;
    for row in &named {
        let text = |k: &str| row.get(k).and_then(Value::as_str).unwrap_or_default();
        let (ws, name) = (text("ws"), text("grp"));
        if !all.iter().any(|(g, _)| g.ws == ws && g.name == name) {
            all.push((implied(ctx, ws, name).await?, false));
        }
    }
    let steps = lock(&r.groups).clone();
    let mut out = Vec::new();
    for (g, is_saved) in &all {
        let (order, _) = ordered(ctx, g).await?;
        let mut runs: Vec<Value> = order
            .iter()
            .map(|p| {
                json!({
                    "run": key_of(&g.ws, &p.name), "name": p.name, "expected_mb": expected_mb(p),
                    // Not chosen: something in the group depends on it.
                    "needed": !g.runs.contains(&p.name),
                    "depends_on": p.depends_on,
                })
            })
            .collect();
        for name in g
            .runs
            .iter()
            .filter(|n| !order.iter().any(|p| &p.name == *n))
        {
            runs.push(json!({ "run": key_of(&g.ws, name), "name": name, "missing": true }));
        }
        let need: u64 = order
            .iter()
            .filter(|p| !is_alive(r, &g.ws, &p.name))
            .map(expected_mb)
            .sum();
        out.push(json!({
            "name": g.name, "ws": g.ws, "saved": is_saved, "runs": runs,
            "containers": g.containers, "compose": g.compose,
            "need_mb": need, "step": steps.get(&g.key()),
        }));
    }
    Ok(json!({ "groups": out }))
}

pub(super) async fn start(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: GroupParams = params(p)?;
    let began = Instant::now();
    let (g, _) = load(ctx, &p).await?;
    let (order, failed) = ordered(ctx, &g).await?;
    if !p.force
        && let Some(over) = too_much(r, ctx, &g, &order)
    {
        // Asked before anything starts, not halfway.
        return Ok(json!({
            "group": g.name, "containers": [], "started": [], "failed": failed,
            "skipped": [], "admission": over,
        }));
    }
    let key = g.key();
    {
        let mut all = lock(&r.groups);
        if all.contains_key(&key) {
            return Err(fail(format!("`{}` is starting already", g.name)));
        }
        all.insert(
            key.clone(),
            Step {
                doing: "containers",
                run: None,
                cancelled: false,
            },
        );
    }
    let doing = Doing { r, ctx, key };
    let mut out = bring_up(r, ctx, &g, &order, failed, (p.debug, p.suspend), &doing).await?;
    out["group"] = json!(g.name);
    out["cancelled"] = json!(doing.cancelled());
    out["elapsed_ms"] = json!(u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX));
    Ok(out)
}

fn too_much(r: &Runner, ctx: &ModuleContext, g: &Group, order: &[Profile]) -> Option<Value> {
    let need: u64 = order
        .iter()
        .filter(|p| !is_alive(r, &g.ws, &p.name))
        .map(expected_mb)
        .sum();
    if need == 0 {
        return None;
    }
    let (budget_mb, _) = budget(ctx);
    let (seats, others) = seats(r, "");
    // Freezing one of its own to start the group helps nobody.
    let own: BTreeSet<String> = order.iter().map(|p| key_of(&g.ws, &p.name)).collect();
    let (mine, free): (Vec<Seat>, Vec<Seat>) =
        seats.into_iter().partition(|s| own.contains(&s.run));
    let fixed = others + mine.iter().map(Seat::counted_mb).sum::<u64>();
    governor::admit(budget_mb, fixed, &free, need, &g.name)
}

/// Containers of the group: those from compose files, then the saved ones.
async fn containers_up(ctx: &ModuleContext, g: &Group) -> (Vec<Value>, Vec<Value>) {
    let mut started: Vec<Value> = Vec::new();
    let mut failed = Vec::new();
    let mut asked: Vec<(String, &str, Value)> = g
        .compose
        .iter()
        .map(|c| {
            (
                c.services.join(", "),
                "containers.compose.up",
                json!({ "ws": g.ws, "file": c.file, "services": c.services, "reuse": true }),
            )
        })
        .collect();
    asked.extend(g.containers.iter().map(|name| {
        (
            name.clone(),
            "containers.start",
            json!({ "ws": g.ws, "name": name }),
        )
    }));
    for (what, command, params) in asked {
        match ctx.invoke(command, params).await {
            Ok(v) => {
                for c in v["started"].as_array().into_iter().flatten() {
                    if !started.iter().any(|s| s["container"] == c["container"]) {
                        started.push(c.clone());
                    }
                }
            }
            Err(e) => failed.push(json!({ "container": what, "error": e.to_string() })),
        }
    }
    (started, failed)
}

async fn bring_up(
    r: &Runner,
    ctx: &ModuleContext,
    g: &Group,
    order: &[Profile],
    mut failed: Vec<Value>,
    (debug, suspend): (bool, bool),
    doing: &Doing<'_>,
) -> R<Value> {
    let mut started: Vec<Value> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    let (containers, broken) = if g.has_containers() {
        doing.step("containers", None);
        containers_up(ctx, g).await
    } else {
        (Vec::new(), Vec::new())
    };
    if !broken.is_empty() {
        // Services without their database only fail later, with worse words.
        failed.extend(broken);
        skipped.extend(
            order
                .iter()
                .map(|p| json!({ "run": key_of(&g.ws, &p.name), "because": "containers" })),
        );
        return Ok(json!({
            "containers": containers, "started": started, "failed": failed, "skipped": skipped,
        }));
    }
    let instance = Instance {
        debug,
        suspend: debug && suspend,
        ..Instance::default()
    };
    // Started, not yet known to be ready.
    let mut open: Vec<&Profile> = Vec::new();
    let mut lost: BTreeSet<&str> = BTreeSet::new();
    for prof in order {
        if doing.cancelled() {
            break;
        }
        for d in &prof.depends_on {
            if let Some(i) = open.iter().position(|p| &p.name == d) {
                let dep = open.remove(i);
                if let Err(e) = ready(r, g, dep, &mut started, doing).await {
                    failed.push(failure(&g.ws, &dep.name, &e));
                    lost.insert(&dep.name);
                }
            }
        }
        let key = key_of(&g.ws, &prof.name);
        if doing.cancelled() {
            break;
        }
        if let Some(d) = prof.depends_on.iter().find(|d| lost.contains(d.as_str())) {
            skipped.push(json!({ "run": key, "because": key_of(&g.ws, d) }));
            lost.insert(&prof.name);
            continue;
        }
        doing.step("building", Some(&key));
        let mut own = prof.clone();
        if g.runs.contains(&prof.name) {
            own.group = Some(g.name.clone());
        }
        match start_one(r, ctx, &g.ws, &own, &instance, true, false).await {
            Ok(v) => {
                if v["already_running"] != true {
                    open.push(prof);
                }
                started.push(v);
            }
            Err(_) if doing.cancelled() => break,
            Err(e) => {
                failed.push(failure(&g.ws, &prof.name, &e));
                lost.insert(&prof.name);
            }
        }
    }
    for prof in open {
        if doing.cancelled() {
            // Stop came while it was being launched.
            if let Some(run) = r.run(&key_of(&g.ws, &prof.name)) {
                stop(ctx, &run, Status::Stopping).await?;
            }
        } else if let Err(e) = ready(r, g, prof, &mut started, doing).await
            && !doing.cancelled()
        {
            failed.push(failure(&g.ws, &prof.name, &e));
        }
    }
    // One that ended while it started is only among the failed.
    started.retain(|s| !failed.iter().any(|f| f["run"] == s["run"]));
    Ok(json!({
        "containers": containers, "started": started, "failed": failed, "skipped": skipped,
    }))
}

/// Waits until it answers, and keeps how long that took.
async fn ready(
    r: &Runner,
    g: &Group,
    prof: &Profile,
    started: &mut [Value],
    doing: &Doing<'_>,
) -> R<()> {
    let key = key_of(&g.ws, &prof.name);
    let Some(run) = r.run(&key) else {
        return Ok(());
    };
    doing.step("waiting", Some(&key));
    let (ports, began) = {
        let st = lock(&run.st);
        (st.ports.clone(), st.began)
    };
    let ms = wait_ready(&run, prof, &ports, began).await?;
    lock(&run.st).ready_ms = Some(ms);
    if let Some(s) = started.iter_mut().find(|s| s["run"] == key.as_str()) {
        s["ready_ms"] = json!(ms);
    }
    Ok(())
}

pub(super) async fn stop_group(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: GroupParams = params(p)?;
    let (g, _) = load(ctx, &p).await?;
    if let Some(s) = lock(&r.groups).get_mut(&g.key()) {
        s.cancelled = true;
    }
    // What another group that runs also uses is left to it.
    let used: Vec<Group> = saved(ctx)
        .await?
        .into_iter()
        .filter(|o| {
            o.key() != g.key()
                && o.runs
                    .iter()
                    .any(|n| !(o.ws == g.ws && g.runs.contains(n)) && is_alive(r, &o.ws, n))
        })
        .collect();
    let mut kept: Vec<Value> = Vec::new();
    let mut stopped = Vec::new();
    let (order, _) = ordered(ctx, &g).await?;
    // Only the group's own: what they depend on may serve others.
    for prof in order.iter().rev().filter(|p| g.runs.contains(&p.name)) {
        let key = key_of(&g.ws, &prof.name);
        if let Some(o) = used
            .iter()
            .find(|o| o.ws == g.ws && o.runs.contains(&prof.name))
        {
            if is_alive(r, &g.ws, &prof.name) {
                kept.push(json!({ "run": key, "for": o.name }));
            }
        } else if let Some(run) = r.run(&key) {
            stopped.push(stop(ctx, &run, Status::Stopping).await?);
        }
    }
    let mut containers: Vec<Value> = Vec::new();
    for c in &g.compose {
        let shared = |s: &String| {
            used.iter()
                .find(|o| {
                    o.compose
                        .iter()
                        .any(|x| x.file == c.file && x.services.contains(s))
                })
                .map(|o| o.name.clone())
        };
        let mut own = Vec::new();
        for s in &c.services {
            match shared(s) {
                Some(by) => kept.push(json!({ "container": s, "for": by })),
                None => own.push(s),
            }
        }
        // What others still use may be what these need: only the named ones.
        if !own.is_empty() {
            let v = ctx
                .invoke(
                    "containers.compose.stop",
                    json!({ "ws": g.ws, "file": c.file, "services": own, "only": own.len() != c.services.len() }),
                )
                .await?;
            containers.extend(v["stopped"].as_array().cloned().unwrap_or_default());
        }
    }
    containers.extend(stop_saved(ctx, &g, &used, &mut kept).await?);
    Ok(json!({ "group": g.name, "stopped": stopped, "containers": containers, "kept": kept }))
}

async fn stop_saved(
    ctx: &ModuleContext,
    g: &Group,
    used: &[Group],
    kept: &mut Vec<Value>,
) -> R<Vec<Value>> {
    let mut out = Vec::new();
    if g.containers.is_empty() {
        return Ok(out);
    }
    // No engine, nothing to stop.
    let Ok(v) = ctx.invoke("containers.list", json!({ "ws": g.ws })).await else {
        return Ok(out);
    };
    for name in g.containers.iter().rev() {
        let Some(c) = v["containers"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|c| c["name"] == name.as_str() && c["state"] == "running")
        else {
            continue;
        };
        if let Some(o) = used
            .iter()
            .find(|o| o.ws == g.ws && o.containers.contains(name))
        {
            kept.push(json!({ "container": name, "for": o.name }));
            continue;
        }
        ctx.invoke(
            "containers.stop",
            json!({ "ws": g.ws, "container": c["container"] }),
        )
        .await?;
        out.push(c["container"].clone());
    }
    Ok(out)
}
