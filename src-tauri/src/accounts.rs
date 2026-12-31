//! Steam and Epic accounts signed in on this PC, as `Platform|Uid|` prefixes
//! of the Stats API's `PrimaryId`. Used to learn which player is you.

#[cfg(not(windows))]
pub fn local() -> Vec<String> {
    // Lets the simulator exercise automatic detection.
    std::env::var("RL_DEMO_ACCOUNT").into_iter().collect()
}

#[cfg(windows)]
pub fn local() -> Vec<String> {
    let steam = active_steam_id()
        .or_else(|| {
            let vdf = crate::config::steam_root()?.join("config").join("loginusers.vdf");
            last_steam_id(&std::fs::read_to_string(vdf).ok()?)
        })
        .map(|id| format!("Steam|{id}|"));

    let mut epic: Vec<String> = std::env::var_os("LOCALAPPDATA")
        .map(|p| epic_ids_in(std::path::Path::new(&p)))
        .unwrap_or_default();
    epic.extend(epic_registry_id());
    epic.sort();
    epic.dedup();

    steam.into_iter().chain(epic.into_iter().map(|id| format!("Epic|{id}|"))).collect()
}

/// Accounts the Epic launcher has used, read from file and folder names only.
/// The original launcher keeps an `<account id>.dat` each; the 2026 rewrite
/// keeps a cache folder each.
#[cfg_attr(not(windows), allow(dead_code))]
fn epic_ids_in(local_app_data: &std::path::Path) -> Vec<String> {
    let old = local_app_data.join("EpicGamesLauncher").join("Saved").join("Data");
    let new = local_app_data.join(crate::config::EPIC_LAUNCHER_2).join("cache").join("prod").join("account");
    [(old, ".dat"), (new, "")]
        .into_iter()
        .filter_map(|(dir, suffix)| Some((std::fs::read_dir(dir).ok()?, suffix)))
        .flat_map(|(files, suffix)| {
            files.flatten().filter_map(move |f| epic_id(f.file_name().to_str()?.strip_suffix(suffix)?))
        })
        .collect()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn epic_id(id: &str) -> Option<String> {
    (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| id.to_ascii_lowercase())
}

#[cfg(windows)]
fn epic_registry_id() -> Option<String> {
    let id: String = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Epic Games\Unreal Engine\Identifiers")
        .ok()?
        .get_value("AccountId")
        .ok()?;
    epic_id(&id)
}

/// The account Steam is signed in to right now, straight from Steam.
#[cfg(windows)]
fn active_steam_id() -> Option<String> {
    let account: u32 = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Valve\Steam\ActiveProcess")
        .ok()?
        .get_value("ActiveUser")
        .ok()?;
    steam_id64(account)
}

/// Steam stores the short account number; the Stats API uses the long one.
#[cfg_attr(not(windows), allow(dead_code))]
fn steam_id64(account: u32) -> Option<String> {
    // Zero means signed out.
    (account != 0).then(|| (76_561_197_960_265_728 + u64::from(account)).to_string())
}

/// The last account used, from `loginusers.vdf`. Steam doesn't always write
/// `MostRecent`, so without it the newest `timestamp` wins.
#[cfg_attr(not(windows), allow(dead_code))]
fn last_steam_id(vdf: &str) -> Option<String> {
    let mut best: Option<((bool, u64), &str)> = None;
    let mut id = None;
    let mut rank = (false, 0);
    for line in vdf.lines() {
        let mut quoted = line.split('"').skip(1).step_by(2);
        match (quoted.next(), quoted.next()) {
            (Some(k), None) if k.len() == 17 && k.bytes().all(|b| b.is_ascii_digit()) => {
                id = Some(k);
                rank = (false, 0);
            }
            (Some(k), Some(v)) if k.eq_ignore_ascii_case("MostRecent") => rank.0 = v == "1",
            (Some(k), Some(v)) if k.eq_ignore_ascii_case("timestamp") => rank.1 = v.parse().unwrap_or(0),
            _ => {}
        }
        // The account being read replaces its own earlier rank.
        if let Some(id) = id {
            if best.is_none_or(|(r, i)| i == id || rank > r) {
                best = Some((rank, id));
            }
        }
    }
    best.map(|(_, id)| id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vdf(users: &[(&str, &str)]) -> String {
        let users: String = users.iter().map(|(id, body)| format!("\t\"{id}\"\n\t{{\n{body}\n\t}}\n")).collect();
        format!("\"users\"\n{{\n{users}}}")
    }

    const A: &str = "76561198000000001";
    const B: &str = "76561198000000002";

    #[test]
    fn picks_the_most_recent_steam_account() {
        let v = vdf(&[
            (A, "\"MostRecent\"\t\"0\"\n\"timestamp\"\t\"900\""),
            (B, "\"PersonaName\"\t\"1\"\n\"MostRecent\"\t\"1\"\n\"timestamp\"\t\"100\""),
        ]);
        assert_eq!(last_steam_id(&v).as_deref(), Some(B));
    }

    #[test]
    fn copes_without_most_recent() {
        let one = vdf(&[(A, "\"AutoLogin\"\t\"1\"\n\"timestamp\"\t\"1798583023\"")]);
        assert_eq!(last_steam_id(&one).as_deref(), Some(A));
        for users in [
            [(A, "\"timestamp\"\t\"900\""), (B, "\"timestamp\"\t\"100\"")],
            [(B, "\"timestamp\"\t\"100\""), (A, "\"timestamp\"\t\"900\"")],
        ] {
            assert_eq!(last_steam_id(&vdf(&users)).as_deref(), Some(A));
        }
        assert_eq!(last_steam_id(&vdf(&[])), None);
    }

    #[test]
    fn finds_epic_accounts_from_both_launchers() {
        let (a, b) = ("0123456789abcdef0123456789abcdef", "fedcba9876543210fedcba9876543210");
        let root = std::env::temp_dir().join(format!("rl-demo-count-epic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let old = root.join("EpicGamesLauncher").join("Saved").join("Data");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join(format!("{a}.dat")), "").unwrap();
        std::fs::write(old.join("other.dat"), "").unwrap();
        let new = root.join(crate::config::EPIC_LAUNCHER_2).join("cache").join("prod").join("account");
        std::fs::create_dir_all(new.join(b)).unwrap();
        assert_eq!(epic_ids_in(&root), [a, b]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn converts_the_registry_account_number() {
        assert_eq!(steam_id64(39_734_273).as_deref(), Some("76561198000000001"));
        assert_eq!(steam_id64(0), None);
    }
}
