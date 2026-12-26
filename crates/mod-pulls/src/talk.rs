//! Threads, drafts and sending a review. A draft lives on this computer until
//! it is sent as one review, so nobody gets it in pieces.

use plugin_sdk::ModuleContext;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::review::{self, About, Item, Verdict};
use crate::{PAGE, Place, PullsModule, R, Ready, ask, fail, params, read, ready};

/// Threads come a hundred at a time; more than this many times is no review.
const ROUNDS: usize = 5;

#[derive(Deserialize)]
struct Which {
    root: String,
    number: u64,
    /// Only what was read before.
    #[serde(default)]
    kept: bool,
}

#[derive(Deserialize)]
struct Save {
    root: String,
    number: u64,
    item: Item,
}

#[derive(Deserialize)]
struct Drop {
    root: String,
    number: u64,
    ids: Vec<String>,
}

#[derive(Deserialize)]
struct Resolve {
    root: String,
    thread: String,
    resolved: bool,
}

#[derive(Deserialize)]
struct Review {
    root: String,
    number: u64,
    /// The commit the person read, and where the pull request left its base.
    head: String,
    from: String,
    verdict: Verdict,
    /// Of the plan the person saw; only that is sent.
    #[serde(default)]
    stamp: Option<String>,
    /// Only these drafts, at once; the others and the summary go on waiting.
    #[serde(default)]
    only: Vec<String>,
}

impl Review {
    /// The drafts that are meant; what was begun before comes along.
    fn meant(&self, items: Vec<Item>) -> Vec<Item> {
        if self.only.is_empty() {
            return items;
        }
        items
            .into_iter()
            .filter(|i| {
                matches!(i, Item::Attempt { .. }) || self.only.iter().any(|id| id == i.id())
            })
            .collect()
    }
}

fn place_of(at: &Place, number: u64) -> String {
    format!("{}#{number}", at.id())
}

pub(crate) async fn at(ctx: &ModuleContext, root: &str) -> R<Place> {
    Place::of(ctx, root)
        .await?
        .ok_or_else(|| fail("this repository has no server with pull requests"))
}

async fn drafts(ctx: &ModuleContext, place: &str) -> R<Vec<Item>> {
    let rows = ctx
        .query(
            "SELECT data FROM pulls_drafts WHERE place = ?1 ORDER BY seq",
            vec![json!(place)],
        )
        .await?;
    Ok(rows
        .iter()
        .filter_map(|r| serde_json::from_str(r["data"].as_str()?).ok())
        .collect())
}

async fn keep(ctx: &ModuleContext, place: &str, item: &Item) -> R<()> {
    let data = json!({ "place": place, "item": item });
    ctx.record("pulls.draft.kept", None, data).await.map(|_| ())
}

async fn drop_items(ctx: &ModuleContext, place: &str, ids: &[String]) -> R<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let data = json!({ "place": place, "ids": ids });
    ctx.record("pulls.draft.dropped", None, data)
        .await
        .map(|_| ())
}

pub(crate) fn is_sha(s: &str) -> bool {
    (40..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn ids_of(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .filter(|i| !matches!(i, Item::Attempt { .. }))
        .map(|i| i.id().to_owned())
        .collect()
}

fn attempt(items: &[Item]) -> Option<Option<&str>> {
    items.iter().find_map(|i| match i {
        Item::Attempt { review, .. } => Some(review.as_deref()),
        _ => None,
    })
}

impl PullsModule {
    pub(crate) async fn threads(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: Which = params(p)?;
        let at = at(ctx, &q.root).await?;
        let place = place_of(&at, q.number);
        let page = format!("{PAGE}talk:{place}");
        let shown: Vec<Item> = drafts(ctx, &place)
            .await?
            .into_iter()
            .filter(|i| !matches!(i, Item::Attempt { .. }))
            .collect();
        let mut out = json!({ "repo": at.repo, "server": at.server, "drafts": shown });
        let why = if q.kept {
            Value::Null
        } else {
            match self.read_threads(ctx, &at, q.number).await? {
                Ok(v) => {
                    self.keep(ctx, vec![(page.clone(), v)]);
                    Value::Null
                }
                Err(why) => why,
            }
        };
        let fresh = why.is_null() && !q.kept;
        if let Some(k) = self.kept(ctx).as_ref().and_then(|k| k.get(&page)) {
            for f in ["threads", "me", "own", "open", "more"] {
                out[f] = k[f].clone();
            }
            if !fresh {
                out["at"] = k["at"].clone();
            }
        }
        out["problem"] = why;
        Ok(out)
    }

    pub(crate) async fn read_threads(
        &self,
        ctx: &ModuleContext,
        at: &Place,
        number: u64,
    ) -> R<Result<Value, Value>> {
        let r = match ready(ctx, at, None).await? {
            Ok(r) => r,
            Err(why) => return Ok(Err(why)),
        };
        let (owner, name) = at.repo.rsplit_once('/').unwrap_or(("", &at.repo));
        let (mut threads, mut after, mut last) = (Vec::new(), Value::Null, Value::Null);
        for _ in 0..ROUNDS {
            let vars = json!({ "owner": owner, "name": name, "number": number, "after": after });
            let b = match ask(ctx, at, &r, read::threads(), vars).await? {
                Ok(b) => b,
                Err(why) => return Ok(Err(why)),
            };
            let pull = &b["data"]["repository"]["pullRequest"];
            if pull.is_null() {
                return Ok(Err(json!({ "kind": "gone",
                    "message": format!("{} has no pull request #{number}.", at.repo) })));
            }
            threads.extend(read::talk(pull));
            let next = &pull["reviewThreads"]["pageInfo"];
            after = next["endCursor"].clone();
            let more = next["hasNextPage"] == true && after.is_string();
            last = json!({ "me": b["data"]["viewer"]["login"], "own": pull["viewerDidAuthor"],
                           "open": pull["state"] == "OPEN", "more": more });
            if !more {
                break;
            }
        }
        last["at"] = json!(host_github::now());
        last["threads"] = json!(threads);
        Ok(Ok(last))
    }

    pub(crate) async fn save_draft(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: Save = params(p)?;
        if let Some(why) = q.item.wrong() {
            return Err(fail(why));
        }
        let place = place_of(&at(ctx, &q.root).await?, q.number);
        let _alone = self.sending.lock().await;
        keep(ctx, &place, &q.item).await?;
        Ok(json!({ "kept": q.item.id() }))
    }

    pub(crate) async fn drop_draft(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: Drop = params(p)?;
        let place = place_of(&at(ctx, &q.root).await?, q.number);
        let _alone = self.sending.lock().await;
        drop_items(ctx, &place, &q.ids).await?;
        Ok(json!({ "dropped": q.ids.len() }))
    }

    pub(crate) async fn resolve(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: Resolve = params(p)?;
        let at = at(ctx, &q.root).await?;
        let r = match ready(ctx, &at, None).await? {
            Ok(r) => r,
            Err(why) => return Ok(json!({ "problem": why })),
        };
        let vars = json!({ "id": q.thread });
        Ok(
            match ask(ctx, &at, &r, read::resolve(q.resolved), vars).await? {
                Ok(_) => json!({ "resolved": q.resolved }),
                Err(why) => json!({ "problem": why }),
            },
        )
    }

    /// The plan of a review from the draft as it is now.
    async fn planned(
        &self,
        ctx: &ModuleContext,
        q: &Review,
        at: &Place,
        items: &[Item],
    ) -> R<Value> {
        // They become arguments of git and part of an address.
        if !is_sha(&q.head) || !is_sha(&q.from) {
            return Err(fail("not a commit"));
        }
        let talk = format!("{PAGE}talk:{}", place_of(at, q.number));
        let page = format!("{PAGE}{}", place_of(at, q.number));
        let (own, open) = {
            let kept = self.kept(ctx);
            let of = |id: &str| kept.as_ref().and_then(|k| k.get(id));
            (
                of(&talk).is_some_and(|k| k["own"] == true)
                    || of(&page).is_some_and(|k| k["pull"]["own"] == true),
                of(&talk).is_none_or(|k| k["open"] != false),
            )
        };
        let diff = ctx
            .invoke(
                "git.diff",
                json!({ "root": q.root, "from": q.from, "to": q.head }),
            )
            .await?;
        let web = at.url.trim_end_matches('/').trim_end_matches(".git");
        let about = About {
            web,
            head: &q.head,
            from: &q.from,
            own,
            open,
        };
        let mut plan = review::plan(items, &diff, q.verdict, &about);
        plan["repo"] = json!(at.repo);
        plan["server"] = json!(at.server);
        Ok(plan)
    }

    pub(crate) async fn plan_review(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: Review = params(p)?;
        let at = at(ctx, &q.root).await?;
        let items = q.meant(drafts(ctx, &place_of(&at, q.number)).await?);
        self.planned(ctx, &q, &at, &items).await
    }

    pub(crate) async fn send_review(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: Review = params(p)?;
        let at = at(ctx, &q.root).await?;
        let place = place_of(&at, q.number);
        // Two clicks are one review, and nothing is written while it goes out.
        let _alone = self.sending.lock().await;
        let mut items = q.meant(drafts(ctx, &place).await?);
        if let Some(out) = arrived(ctx, &at, &place, &items).await? {
            match out {
                Ok(url) => {
                    items = q.meant(drafts(ctx, &place).await?);
                    if ids_of(&items).is_empty() {
                        return Ok(json!({ "sent": true, "url": url }));
                    }
                }
                Err(why) => return Ok(json!({ "problem": why })),
            }
        }
        let plan = self.planned(ctx, &q, &at, &items).await?;
        if q.stamp.as_deref() != plan["stamp"].as_str() {
            return Err(fail(
                "the draft changed since it was shown; look at it once more",
            ));
        }
        if let Some(why) = plan["problems"][0].as_str() {
            return Err(fail(why));
        }
        let r = match ready(ctx, &at, None).await? {
            Ok(r) => r,
            Err(why) => return Ok(json!({ "problem": why })),
        };
        let done = ids_of(&items);
        let out = Sending {
            ctx,
            at: &at,
            r: &r,
            place: &place,
            number: q.number,
            ids: &done,
        }
        .run(&plan, attempt(&items))
        .await?;
        Ok(match out {
            Ok(url) => {
                drop_items(ctx, &place, &done).await?;
                drop_items(ctx, &place, &["attempt".to_owned()]).await?;
                json!({ "sent": true, "url": url })
            }
            Err(why) => json!({ "problem": why }),
        })
    }
}

/// Another set of drafts was sent before and its answer got lost: when it did
/// arrive, those drafts are done and leave the ones that wait now alone.
async fn arrived(
    ctx: &ModuleContext,
    at: &Place,
    place: &str,
    items: &[Item],
) -> R<Option<Result<Value, Value>>> {
    let Some((id, was)) = items.iter().find_map(|i| match i {
        Item::Attempt {
            review: Some(id),
            ids,
            ..
        } if !ids.is_empty() => Some((id, ids)),
        _ => None,
    }) else {
        return Ok(None);
    };
    let now = ids_of(items);
    if was.len() == now.len() && was.iter().all(|w| now.contains(w)) {
        return Ok(None);
    }
    let r = match ready(ctx, at, None).await? {
        Ok(r) => r,
        Err(why) => return Ok(Some(Err(why))),
    };
    match ask(ctx, at, &r, read::review(), json!({ "id": id })).await? {
        Ok(b) => {
            let it = &b["data"]["node"];
            if it["state"].as_str().is_none_or(|s| s == "PENDING") {
                return Ok(None);
            }
            let mut gone = was.clone();
            gone.push("attempt".to_owned());
            drop_items(ctx, place, &gone).await?;
            Ok(Some(Ok(it["url"].clone())))
        }
        Err(why) if why["kind"] == "refused" => Ok(None),
        Err(why) => Ok(Some(Err(why))),
    }
}

/// One review on its way: begun on the server where only its author sees it,
/// filled, and published at the end.
struct Sending<'a> {
    ctx: &'a ModuleContext,
    at: &'a Place,
    r: &'a Ready,
    place: &'a str,
    number: u64,
    ids: &'a [String],
}

impl Sending<'_> {
    async fn ask(&self, text: String, vars: Value) -> R<Result<Value, Value>> {
        ask(self.ctx, self.at, self.r, text, vars).await
    }

    async fn mark(&self, review: Option<String>) -> R<()> {
        let id = "attempt".to_owned();
        keep(
            self.ctx,
            self.place,
            &Item::Attempt {
                id,
                review,
                ids: self.ids.to_vec(),
            },
        )
        .await
    }

    /// Takes back what was begun; what cannot be reached now is found next time.
    async fn take_back(&self, id: &str) -> R<()> {
        let gone = self.ask(read::take_back(), json!({ "id": id })).await?;
        if gone.is_ok() {
            drop_items(self.ctx, self.place, &["attempt".to_owned()]).await?;
        }
        Ok(())
    }

    async fn run(&self, plan: &Value, begun: Option<Option<&str>>) -> R<Result<Value, Value>> {
        // The answer to the last try may have been lost after it arrived.
        if let Some(Some(id)) = begun {
            match self.ask(read::review(), json!({ "id": id })).await? {
                Ok(b) => {
                    let it = &b["data"]["node"];
                    if it["state"].as_str().is_some_and(|s| s != "PENDING") {
                        return Ok(Ok(it["url"].clone()));
                    }
                }
                Err(why) if why["kind"] == "refused" => {}
                Err(why) => return Ok(Err(why)),
            }
        }
        let (owner, name) = self.at.repo.rsplit_once('/').unwrap_or(("", &self.at.repo));
        let vars = json!({ "owner": owner, "name": name, "number": self.number });
        let now = match self.ask(read::before_sending(), vars).await? {
            Ok(b) => b["data"]["repository"]["pullRequest"].clone(),
            Err(why) => return Ok(Err(why)),
        };
        let Some(pull) = now["id"].as_str() else {
            return Ok(Err(json!({ "kind": "gone",
                "message": format!("{} has no pull request #{}.", self.at.repo, self.number) })));
        };
        if let Some(p) = now["reviews"]["nodes"].get(0) {
            let id = p["id"].as_str().unwrap_or_default();
            let ours = match begun {
                Some(Some(mine)) => mine == id,
                Some(None) => review::is_ours(p, plan),
                None => false,
            };
            if !ours {
                return Ok(Err(json!({ "kind": "pending", "url": p["url"],
                    "message": "You have an unfinished review of this pull request on GitHub. Submit or discard it there first: GitHub keeps only one at a time." })));
            }
            if let Err(why) = self.ask(read::take_back(), json!({ "id": id })).await? {
                return Ok(Err(why));
            }
        }
        self.mark(None).await?;
        let threads: Vec<&Value> = plan["threads"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| &t["send"])
            .collect();
        let input = json!({ "pullRequestId": pull, "commitOID": plan["head"], "threads": threads });
        let made = match self.ask(read::begin(), json!({ "input": input })).await? {
            Ok(b) => b["data"]["addPullRequestReview"]["pullRequestReview"]["id"]
                .as_str()
                .map(str::to_owned),
            Err(why) => {
                // Refused means that nothing was made; without an answer nobody knows.
                if why["kind"] != "offline" {
                    drop_items(self.ctx, self.place, &["attempt".to_owned()]).await?;
                }
                return Ok(Err(why));
            }
        };
        let Some(id) = made else {
            return Err(fail(
                "GitHub gave no review back; send it again to check what arrived",
            ));
        };
        self.mark(Some(id.clone())).await?;
        for reply in plan["replies"].as_array().into_iter().flatten() {
            let input = json!({ "pullRequestReviewId": id, "pullRequestReviewThreadId": reply["thread"],
                                "body": reply["body"] });
            if let Err(why) = self.ask(read::reply(), json!({ "input": input })).await? {
                self.take_back(&id).await?;
                return Ok(Err(why));
            }
        }
        let mut input = json!({ "pullRequestReviewId": id, "event": plan["event"] });
        if plan["body"].as_str().is_some_and(|b| !b.is_empty()) {
            input["body"] = plan["body"].clone();
        }
        match self.ask(read::submit(), json!({ "input": input })).await? {
            Ok(b) => Ok(Ok(
                b["data"]["submitPullRequestReview"]["pullRequestReview"]["url"].clone(),
            )),
            Err(why) if why["kind"] == "offline" => Ok(Err(json!({ "kind": "offline",
                "message": "The connection broke while sending. Sending again first checks what arrived, so nothing is sent twice." }))),
            Err(why) => {
                self.take_back(&id).await?;
                Ok(Err(why))
            }
        }
    }
}
