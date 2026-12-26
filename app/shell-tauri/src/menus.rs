//! The menus of the system's bar on macOS (D-250). The page owns them: it sends
//! them as data and gets back the id of what was chosen. What the system does
//! itself (Copy, Hide, Quit) are the system's own entries.

use serde::Deserialize;
use tauri::menu::{
    AboutMetadata, CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu,
};
use tauri::{AppHandle, Wry};

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Entry {
    /// `"-"`, a line between groups.
    #[expect(dead_code, reason = "only that it is there matters")]
    Line(String),
    Item(Item),
}

#[derive(Debug, Deserialize)]
pub struct Item {
    id: String,
    label: String,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    checked: Option<bool>,
    enabled: bool,
    #[serde(default)]
    items: Option<Vec<Entry>>,
}

type Made = Box<dyn IsMenuItem<Wry>>;

/// The entries that act on whatever has the keyboard; only the system can do that everywhere.
fn own(app: &AppHandle, item: &Item) -> Option<tauri::Result<PredefinedMenuItem<Wry>>> {
    let label = Some(item.label.as_str());
    Some(match item.id.as_str() {
        "edit.cut" => PredefinedMenuItem::cut(app, label),
        "edit.copy" => PredefinedMenuItem::copy(app, label),
        "edit.paste" => PredefinedMenuItem::paste(app, label),
        "edit.selectAll" => PredefinedMenuItem::select_all(app, label),
        _ => return None,
    })
}

fn entry(app: &AppHandle, e: &Entry) -> tauri::Result<Made> {
    let item = match e {
        Entry::Line(_) => return Ok(Box::new(PredefinedMenuItem::separator(app)?)),
        Entry::Item(i) => i,
    };
    if let Some(p) = own(app, item) {
        return Ok(Box::new(p?));
    }
    if let Some(items) = &item.items {
        return Ok(Box::new(submenu(app, &item.label, item.enabled, items)?));
    }
    let make = |key: Option<&str>| -> tauri::Result<Made> {
        Ok(match item.checked {
            Some(on) => Box::new(CheckMenuItem::with_id(
                app,
                &item.id,
                &item.label,
                item.enabled,
                on,
                key,
            )?),
            None => Box::new(MenuItem::with_id(
                app,
                &item.id,
                &item.label,
                item.enabled,
                key,
            )?),
        })
    };
    // A key the system cannot write leaves the entry without one.
    make(item.key.as_deref()).or_else(|_| make(None))
}

fn submenu(
    app: &AppHandle,
    label: &str,
    enabled: bool,
    items: &[Entry],
) -> tauri::Result<Submenu<Wry>> {
    let menu = Submenu::new(app, label, enabled)?;
    for e in items {
        menu.append(entry(app, e)?.as_ref())?;
    }
    Ok(menu)
}

/// The menu named after the application, which only macOS has.
fn app_menu(app: &AppHandle) -> tauri::Result<Submenu<Wry>> {
    let name = core_product::DISPLAY_NAME;
    let about = AboutMetadata {
        name: Some(name.to_owned()),
        version: Some(env!("CARGO_PKG_VERSION").to_owned()),
        ..Default::default()
    };
    let line = || PredefinedMenuItem::separator(app);
    Submenu::with_items(
        app,
        name,
        true,
        &[
            &PredefinedMenuItem::about(app, None, Some(about))?,
            &line()?,
            &MenuItem::with_id(app, "ui.settings.open", "Settings…", true, None::<&str>)?,
            &line()?,
            &PredefinedMenuItem::services(app, None)?,
            &line()?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &line()?,
            &PredefinedMenuItem::quit(app, None)?,
        ],
    )
}

/// Puts the page's menus into the system's bar, in place of those before.
pub fn set(app: &AppHandle, menus: &[Entry]) -> tauri::Result<()> {
    let bar = Menu::new(app)?;
    bar.append(&app_menu(app)?)?;
    let mut window = None;
    let mut help = None;
    for e in menus {
        let Entry::Item(m) = e else { continue };
        let menu = submenu(
            app,
            &m.label,
            m.enabled,
            m.items.as_deref().unwrap_or_default(),
        )?;
        if m.label == "Window" {
            menu.prepend_items(&[
                &PredefinedMenuItem::minimize(app, None)?,
                &PredefinedMenuItem::maximize(app, None)?,
                &PredefinedMenuItem::fullscreen(app, None)?,
                &PredefinedMenuItem::separator(app)?,
            ])?;
            window = Some(menu.clone());
        } else if m.label == "Help" {
            help = Some(menu.clone());
        }
        bar.append(&menu)?;
    }
    app.set_menu(bar)?;
    // The system adds its own to these: the windows, and a search in the menus.
    #[cfg(target_os = "macos")]
    {
        if let Some(m) = window {
            m.set_as_windows_menu_for_nsapp()?;
        }
        if let Some(m) = help {
            m.set_as_help_menu_for_nsapp()?;
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (window, help);
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::Entry;

    #[test]
    fn the_page_s_menus_are_read() {
        let menus: Vec<Entry> = serde_json::from_str(
            r#"[{"id":"own.0","label":"File","enabled":true,"items":[
                {"id":"files.new","label":"New…","key":"Super+N","enabled":false},"-",
                {"id":"editor.toggleAutosave","label":"Autosave","checked":true,"enabled":true}]}]"#,
        )
        .unwrap();
        let [Entry::Item(file)] = menus.as_slice() else {
            panic!("one menu");
        };
        let [Entry::Item(new), Entry::Line(_), Entry::Item(save)] = file.items.as_deref().unwrap()
        else {
            panic!("two entries and a line");
        };
        assert_eq!((new.key.as_deref(), new.enabled), (Some("Super+N"), false));
        assert_eq!(save.checked, Some(true));
    }
}
