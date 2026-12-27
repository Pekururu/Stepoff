//! The HTML presets the official Arma 3 Launcher imports and exports.

use regex::Regex;

use crate::sources::DiscoveredAddon;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preset {
    pub name: String,
    pub mods: Vec<PresetMod>,
    pub dlcs: Vec<PresetDlc>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetMod {
    pub name: String,
    /// Only local mods name their folder.
    pub folder: Option<String>,
    pub workshop_id: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetDlc {
    pub name: String,
    pub app_id: u32,
}

impl PresetMod {
    /// Repacked mods often keep the Workshop ID of another mod, so an ID that
    /// several addons share says nothing; those are written as local mods.
    pub fn from_addon(addon: &DiscoveredAddon, catalog: &[DiscoveredAddon]) -> Self {
        let workshop_id = addon.workshop_id.filter(|id| {
            *id > 0
                && catalog
                    .iter()
                    .filter(|other| other.workshop_id == Some(*id))
                    .count()
                    == 1
        });
        Self {
            name: addon.name.clone(),
            folder: workshop_id.is_none().then(|| addon.folder.clone()),
            workshop_id,
        }
    }

    pub fn link(&self) -> Option<String> {
        self.workshop_id
            .map(|id| format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}"))
    }

    /// By Workshop ID when it points at one addon, else by folder or name.
    pub fn find<'a>(&self, catalog: &'a [DiscoveredAddon]) -> Option<&'a DiscoveredAddon> {
        let same_id = catalog
            .iter()
            .filter(|addon| self.workshop_id.is_some() && addon.workshop_id == self.workshop_id)
            .collect::<Vec<_>>();
        if let [addon] = same_id[..] {
            return Some(addon);
        }
        let wanted = [self.folder.as_deref(), Some(&self.name)];
        wanted.into_iter().flatten().map(plain).find_map(|wanted| {
            catalog.iter().find(|addon| {
                !wanted.is_empty()
                    && (plain(&addon.folder) == wanted || plain(&addon.name) == wanted)
            })
        })
    }
}

fn plain(name: &str) -> String {
    name.chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn parse(html: &str) -> Result<Preset, String> {
    let name = capture(
        r#"(?is)<meta\b[^>]*name\s*=\s*"arma:PresetName"[^>]*content\s*=\s*"([^"]*)""#,
        html,
    );
    let mods = rows(html, "ModContainer")
        .into_iter()
        .filter_map(|row| {
            let local = capture(r#"(?is)data-meta\s*=\s*"local:([^"]*)""#, row);
            let mut local = local.as_deref().unwrap_or_default().split('|').skip(1);
            Some(PresetMod {
                name: display_name(row)?,
                folder: local
                    .next()
                    .filter(|folder| !folder.is_empty())
                    .map(str::to_owned),
                workshop_id: capture(r#"(?i)href\s*=\s*"[^"]*[?&;]id=(\d+)"#, row)
                    .and_then(|id| id.parse().ok()),
            })
        })
        .collect::<Vec<_>>();
    let dlcs = rows(html, "DlcContainer")
        .into_iter()
        .filter_map(|row| {
            Some(PresetDlc {
                name: display_name(row)?,
                app_id: capture(r#"(?i)href\s*=\s*"[^"]*/app/(\d+)"#, row)?
                    .parse()
                    .ok()?,
            })
        })
        .collect::<Vec<_>>();
    if mods.is_empty() && dlcs.is_empty() {
        return Err("This file is not an Arma 3 Launcher preset, or it is empty.".into());
    }
    Ok(Preset {
        name: name.unwrap_or_default(),
        mods,
        dlcs,
    })
}

fn rows<'a>(html: &'a str, kind: &str) -> Vec<&'a str> {
    Regex::new(&format!(
        r#"(?is)<tr\b[^>]*data-type\s*=\s*"{kind}"[^>]*>(.*?)</tr\s*>"#
    ))
    .expect("valid preset row regex")
    .captures_iter(html)
    .filter_map(|row| row.get(1))
    .map(|row| row.as_str())
    .collect()
}

fn display_name(row: &str) -> Option<String> {
    capture(r#"(?is)data-type\s*=\s*"DisplayName"[^>]*>([^<]*)<"#, row)
        .filter(|name| !name.is_empty())
}

fn capture(pattern: &str, text: &str) -> Option<String> {
    let value = Regex::new(pattern)
        .expect("valid preset regex")
        .captures(text)?[1]
        .to_owned();
    Some(unescape(value.trim()))
}

fn unescape(text: &str) -> String {
    Regex::new(r"(?i)&(?:#(\d+)|#x([0-9a-f]+)|(amp|lt|gt|quot|apos));")
        .expect("valid entity regex")
        .replace_all(text, |found: &regex::Captures| {
            let code = match (found.get(1), found.get(2)) {
                (Some(decimal), _) => decimal.as_str().parse().ok(),
                (_, Some(hex)) => u32::from_str_radix(hex.as_str(), 16).ok(),
                _ => Some(match found[3].to_ascii_lowercase().as_str() {
                    "amp" => u32::from(b'&'),
                    "lt" => u32::from(b'<'),
                    "gt" => u32::from(b'>'),
                    "quot" => u32::from(b'"'),
                    _ => u32::from(b'\''),
                }),
            };
            code.and_then(char::from_u32).unwrap_or(' ').to_string()
        })
        .into_owned()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn render(preset: &Preset) -> String {
    let name = escape(&preset.name);
    let row = |kind: &str, name: &str, origin: &str, link: &str| {
        format!(
            "        <tr data-type=\"{kind}\">\n          <td data-type=\"DisplayName\">{name}</td>\n{origin}          <td>{link}</td>\n        </tr>\n"
        )
    };
    let anchor = |url: &str| format!("<a href=\"{url}\" data-type=\"Link\">{url}</a>");
    let mods = preset
        .mods
        .iter()
        .map(|item| {
            let name = escape(&item.name);
            let (origin, link) = match item.link() {
                Some(url) => ("steam\">Steam", anchor(&url)),
                None => (
                    "local\">Local",
                    format!(
                        "<span class=\"whups\" data-meta=\"local:{}|{}|\">Not on the Steam Workshop</span>",
                        escape(&item.name.replace('|', " ")),
                        escape(item.folder.as_deref().unwrap_or_default())
                    ),
                ),
            };
            let origin = format!("          <td><span class=\"from-{origin}</span></td>\n");
            row("ModContainer", &name, &origin, &link)
        })
        .collect::<String>();
    let dlcs = preset
        .dlcs
        .iter()
        .map(|item| {
            let url = format!("https://store.steampowered.com/app/{}", item.app_id);
            row("DlcContainer", &escape(&item.name), "", &anchor(&url))
        })
        .collect::<String>();
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<html>
  <!--Created by Arma 3 Launcher: https://arma3.com-->
  <head>
    <meta name="arma:Type" content="preset" />
    <meta name="arma:PresetName" content="{name}" />
    <meta name="generator" content="Stepoff" />
    <title>Arma 3</title>
    <style>
body {{ margin: 0; color: #fff; background: #141718; font: 95%/1.3 Segoe UI, Arial, sans-serif; }}
h1 {{ padding: 20px 20px 0; margin: 0; font-weight: 300; }}
.before-list, .footer {{ padding: 5px 20px 10px; color: #abb5b5; }}
.mod-list, .dlc-list {{ background: #202426; padding: 20px; }}
td {{ padding: 3px 30px 3px 0; }}
a {{ color: #ffb547; }}
.from-steam {{ color: #449ebd; }}
.from-local, .whups {{ color: gray; }}
    </style>
  </head>
  <body>
    <h1>Arma 3 - Preset <strong>{name}</strong></h1>
    <p class="before-list">To import this preset, drag this file onto the Arma 3 Launcher or Stepoff window.</p>
    <div class="mod-list">
      <table>
{mods}      </table>
    </div>
    <div class="dlc-list">
      <table>
{dlcs}      </table>
    </div>
    <div class="footer">Exported by Stepoff.</div>
  </body>
</html>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::SourceKind;

    fn addon(folder: &str, name: &str, workshop_id: Option<u64>) -> DiscoveredAddon {
        DiscoveredAddon {
            id: format!("path:/{folder}"),
            name: name.into(),
            folder: folder.into(),
            subfolder: String::new(),
            path: format!("/{folder}"),
            source_kind: SourceKind::Custom,
            source_id: "test".into(),
            workshop_id,
            is_repository: false,
        }
    }

    #[test]
    fn a_preset_survives_export_and_import() {
        let catalog = [
            addon("@CBA_A3", "Community <Base> \"Addons\"", Some(450_814_997)),
            // Both repacks kept the ID of the mod they came from.
            addon("@LT_Mods", "LT & Mods", Some(424_190_840)),
            addon("@LT_Core", "LT Core", Some(424_190_840)),
            addon("@Own", "Own | mod", None),
        ];
        let preset = Preset {
            name: "Moderne & 'co'".into(),
            mods: catalog
                .iter()
                .map(|addon| PresetMod::from_addon(addon, &catalog))
                .collect(),
            dlcs: vec![PresetDlc {
                name: "Western Sahara".into(),
                app_id: 1_681_170,
            }],
        };
        assert_eq!(preset.mods[0].workshop_id, Some(450_814_997));
        assert_eq!(preset.mods[1].workshop_id, None);
        let read = parse(&render(&preset)).unwrap();
        assert_eq!(read, preset);
        let found = read
            .mods
            .iter()
            .map(|item| &*item.find(&catalog).unwrap().folder)
            .collect::<Vec<_>>();
        assert_eq!(found, ["@CBA_A3", "@LT_Mods", "@LT_Core", "@Own"]);
    }

    #[test]
    fn reads_the_official_launchers_layout() {
        let html = r#"<html><head><meta name="arma:PresetName" content="Op &amp; Co" /></head>
            <tr data-type="ModContainer">
              <td data-type="DisplayName">CBA_A3</td>
              <td><span class="from-steam">Steam</span></td>
              <td><a href="http://steamcommunity.com/sharedfiles/filedetails/?id=450814997" data-type="Link">x</a></td>
            </tr>
            <tr data-type="ModContainer">
              <td data-type="DisplayName">Elsewhere</td>
              <td><span class="whups" data-meta="local:Elsewhere|@else|" /></td>
            </tr>
            <tr data-type="DlcContainer">
              <td data-type="DisplayName">Global Mobilization</td>
              <td><a href="https://store.steampowered.com/app/1042220" data-type="Link">x</a></td>
            </tr>"#;
        let preset = parse(html).unwrap();
        assert_eq!(preset.name, "Op & Co");
        assert_eq!(preset.mods[0].workshop_id, Some(450_814_997));
        assert_eq!(preset.mods[1].folder.as_deref(), Some("@else"));
        assert_eq!(preset.dlcs[0].app_id, 1_042_220);
        assert!(
            preset.mods[1]
                .find(&[addon("@CBA_A3", "CBA", None)])
                .is_none()
        );
        assert!(parse("<html>nothing</html>").is_err());
    }
}
