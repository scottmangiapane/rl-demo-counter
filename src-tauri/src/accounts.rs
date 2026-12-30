//! Steam and Epic accounts signed in on this PC, as `Platform|Uid|` prefixes
//! of the Stats API's `PrimaryId`. Used once, to learn which player is you.

#[cfg(not(windows))]
pub fn local() -> Vec<String> {
    // Lets the simulator exercise automatic detection.
    std::env::var("RL_DEMO_ACCOUNT").into_iter().collect()
}

#[cfg(windows)]
pub fn local() -> Vec<String> {
    let steam = crate::config::steam_root()
        .and_then(|r| std::fs::read_to_string(r.join("config").join("loginusers.vdf")).ok())
        .and_then(|vdf| most_recent_steam_id(&vdf))
        .map(|id| format!("Steam|{id}|"));

    // The Epic launcher keeps one `<account id>.dat` per signed-in account.
    let epic = std::env::var_os("LOCALAPPDATA")
        .map(|p| std::path::PathBuf::from(p).join(r"EpicGamesLauncher\Saved\Data"))
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| f.file_name().to_str()?.strip_suffix(".dat").map(str::to_owned))
        .filter(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(|id| format!("Epic|{id}|"));

    steam.into_iter().chain(epic).collect()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn most_recent_steam_id(vdf: &str) -> Option<String> {
    let mut id = None;
    for line in vdf.lines() {
        let mut quoted = line.split('"').skip(1).step_by(2);
        match (quoted.next(), quoted.next()) {
            (Some(k), None) if k.len() == 17 && k.bytes().all(|b| b.is_ascii_digit()) => id = Some(k),
            (Some(k), Some("1")) if k.eq_ignore_ascii_case("MostRecent") => return id.map(str::to_owned),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn picks_the_most_recent_steam_account() {
        let vdf = "\"users\"\n{\n\t\"76561198000000001\"\n\t{\n\t\t\"MostRecent\"\t\t\"0\"\n\t}\n\t\"76561198000000002\"\n\t{\n\t\t\"PersonaName\"\t\t\"1\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t}\n}";
        assert_eq!(super::most_recent_steam_id(vdf).as_deref(), Some("76561198000000002"));
    }
}
