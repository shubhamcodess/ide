//! What an engine keeps besides containers: images, volumes, networks and the
//! build cache, with what uses each. Things are taken away one by one, by
//! name: nothing is deleted that was not shown first.

use std::collections::{BTreeMap, BTreeSet};

use bollard::Docker;
use bollard::query_parameters as q;
use plugin_sdk::ModuleContext;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::module::{Inner, connect, err, short};
use crate::{R, fail, params};

/// Networks every engine has and nobody may remove.
const BUILT_IN: &[&str] = &["bridge", "host", "none"];

fn name_of(c: &Value) -> String {
    c["Names"][0]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches('/')
        .to_owned()
}

/// Which containers use each image (by id), volume and network.
#[derive(Default)]
struct Uses {
    images: BTreeMap<String, BTreeSet<String>>,
    volumes: BTreeMap<String, BTreeSet<String>>,
    networks: BTreeMap<String, BTreeSet<String>>,
}

fn uses(containers: &[Value]) -> Uses {
    let mut u = Uses::default();
    for c in containers {
        let name = name_of(c);
        if let Some(id) = c["ImageID"].as_str() {
            u.images
                .entry(id.to_owned())
                .or_default()
                .insert(name.clone());
        }
        for m in c["Mounts"].as_array().into_iter().flatten() {
            if let Some(v) = m["Name"].as_str() {
                u.volumes
                    .entry(v.to_owned())
                    .or_default()
                    .insert(name.clone());
            }
        }
        for n in c["NetworkSettings"]["Networks"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.keys())
        {
            u.networks
                .entry(n.clone())
                .or_default()
                .insert(name.clone());
        }
    }
    u
}

fn values<T: serde::Serialize>(list: Vec<T>) -> Vec<Value> {
    list.into_iter()
        .map(|x| serde_json::to_value(x).unwrap_or_default())
        .collect()
}

async fn stock(d: &Docker) -> R<Value> {
    let (containers, images, volumes, networks, disk) = tokio::join!(
        d.list_containers(Some(q::ListContainersOptions {
            all: true,
            ..Default::default()
        })),
        d.list_images(None::<q::ListImagesOptions>),
        d.list_volumes(None::<q::ListVolumesOptions>),
        d.list_networks(None::<q::ListNetworksOptions>),
        d.df(None),
    );
    let u = uses(&values(containers.map_err(err)?));
    let images: Vec<Value> = values(images.map_err(err)?)
        .into_iter()
        .map(|i| {
            let id = i["Id"].as_str().unwrap_or_default();
            let tags: Vec<&str> = i["RepoTags"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|t| !t.contains("<none>"))
                .collect();
            json!({
                "id": id, "short": short(id.trim_start_matches("sha256:")), "tags": tags,
                "size_bytes": i["Size"], "created": i["Created"], "used_by": u.images.get(id),
            })
        })
        .collect();
    let volumes: Vec<Value> = volumes
        .map_err(err)?
        .volumes
        .map(values)
        .unwrap_or_default()
        .into_iter()
        .map(|v| {
            let name = v["Name"].as_str().unwrap_or_default();
            json!({
                "name": name, "driver": v["Driver"], "created": v["CreatedAt"],
                "project": v["Labels"]["com.docker.compose.project"],
                "used_by": u.volumes.get(name),
            })
        })
        .collect();
    let networks: Vec<Value> = values(networks.map_err(err)?)
        .into_iter()
        .map(|n| {
            let name = n["Name"].as_str().unwrap_or_default();
            json!({
                "name": name, "driver": n["Driver"], "built_in": BUILT_IN.contains(&name),
                "project": n["Labels"]["com.docker.compose.project"],
                "used_by": u.networks.get(name),
            })
        })
        .collect();
    // Older engines tell it in another shape: then the size is not known.
    let cache = disk
        .ok()
        .and_then(|x| x.build_cache_usage)
        .and_then(|c| c.total_size);
    Ok(json!({
        "images": images, "volumes": volumes, "networks": networks, "build_cache_bytes": cache,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tag {
    image: String,
    /// The new name, `repository:tag`.
    tag: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Image {
    image: String,
    /// Also when several names or a stopped container still hold it.
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    name: String,
}

pub(crate) async fn invoke(
    inner: &Inner,
    ctx: &ModuleContext,
    command: &str,
    p: Value,
) -> R<Value> {
    let (d, _) = connect(inner, ctx, false).await?;
    match command {
        "containers.stock" => stock(&d).await,
        "containers.image.tag" => {
            let t: Tag = params(p)?;
            let (repo, tag) = crate::module::split_image(&t.tag);
            if repo.is_empty() || repo.contains(char::is_whitespace) {
                return Err(fail("a name looks like `repository:tag`"));
            }
            d.tag_image(
                &t.image,
                Some(q::TagImageOptions {
                    repo: Some(repo),
                    tag: Some(tag),
                }),
            )
            .await
            .map_err(err)?;
            Ok(json!({ "tagged": t.tag }))
        }
        "containers.image.remove" => {
            let i: Image = params(p)?;
            let gone = d
                .remove_image(
                    &i.image,
                    Some(q::RemoveImageOptions {
                        force: i.force,
                        ..Default::default()
                    }),
                    None,
                )
                .await
                .map_err(err)?;
            Ok(json!({ "removed": i.image, "layers": gone.len() }))
        }
        "containers.volume.remove" => {
            let n: Named = params(p)?;
            d.remove_volume(&n.name, None::<q::RemoveVolumeOptions>)
                .await
                .map_err(err)?;
            Ok(json!({ "removed": n.name }))
        }
        "containers.network.remove" => {
            let n: Named = params(p)?;
            if BUILT_IN.contains(&n.name.as_str()) {
                return Err(fail(format!("`{}` belongs to the engine", n.name)));
            }
            d.remove_network(&n.name).await.map_err(err)?;
            Ok(json!({ "removed": n.name }))
        }
        "containers.cache.clear" => {
            let r = d
                .prune_build(None::<q::PruneBuildOptions>)
                .await
                .map_err(err)?;
            Ok(json!({ "freed_bytes": r.space_reclaimed }))
        }
        other => Err(plugin_sdk::PluginError::UnknownCommand(other.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn says_what_uses_what() {
        let u = uses(&[json!({
            "Names": ["/db"], "ImageID": "sha256:aa",
            "Mounts": [{ "Name": "data" }, { "Source": "/tmp" }],
            "NetworkSettings": { "Networks": { "shop": {} } },
        })]);
        assert!(u.images["sha256:aa"].contains("db"));
        assert_eq!(u.volumes.len(), 1);
        assert!(u.networks["shop"].contains("db"));
    }
}
