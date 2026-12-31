use super::registry;
use std::{fs, path::PathBuf};

/// The long id of the account in use, as the Stats API gives it.
pub fn account() -> Option<String> {
    let signed_in = registry(r"Software\Valve\Steam\ActiveProcess", "ActiveUser").and_then(long_id);
    signed_in.or_else(|| last_account(&fs::read_to_string(root()?.join(r"config\loginusers.vdf")).ok()?))
}

pub fn installs() -> Vec<PathBuf> {
    let Some(root) = root() else { return Vec::new() };
    let libraries = fs::read_to_string(root.join(r"steamapps\libraryfolders.vdf")).unwrap_or_default();
    let mut folders = libraries_in(&libraries);
    folders.push(root);
    folders.into_iter().map(|f| f.join(r"steamapps\common\rocketleague")).collect()
}

fn root() -> Option<PathBuf> {
    let registered = registry::<String>(r"Software\Valve\Steam", "SteamPath").map(PathBuf::from);
    registered.into_iter().chain([PathBuf::from(r"C:\Program Files (x86)\Steam")]).find(|p| p.is_dir())
}

/// The registry has the short account number, or zero when signed out.
fn long_id(account: u32) -> Option<String> {
    (account != 0).then(|| (76_561_197_960_265_728 + u64::from(account)).to_string())
}

/// The quoted strings on each line of Steam's VDF format: a key and value, or
/// a key alone that names the block after it.
fn vdf(text: &str) -> impl Iterator<Item = (&str, Option<&str>)> {
    text.lines().filter_map(|line| {
        let mut quoted = line.split('"').skip(1).step_by(2);
        Some((quoted.next()?, quoted.next()))
    })
}

fn libraries_in(text: &str) -> Vec<PathBuf> {
    vdf(text).filter(|(key, _)| *key == "path").filter_map(|(_, v)| Some(v?.replace(r"\\", r"\").into())).collect()
}

/// The last account used. Steam doesn't always write `MostRecent`, so without
/// it the newest `timestamp` wins.
fn last_account(text: &str) -> Option<String> {
    let mut accounts: Vec<(bool, u64, &str)> = Vec::new();
    for (key, value) in vdf(text) {
        match (value, accounts.last_mut()) {
            (None, _) if key.parse::<u64>().is_ok() => accounts.push((false, 0, key)),
            (Some(v), Some(account)) if key.eq_ignore_ascii_case("MostRecent") => account.0 = v == "1",
            (Some(v), Some(account)) if key.eq_ignore_ascii_case("timestamp") => account.1 = v.parse().unwrap_or(0),
            _ => {}
        }
    }
    accounts.into_iter().max().map(|(.., id)| id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "76561198000000001";
    const B: &str = "76561198000000002";

    fn users(users: &[(&str, &str)]) -> String {
        let users: String = users.iter().map(|(id, body)| format!("\t\"{id}\"\n\t{{\n{body}\n\t}}\n")).collect();
        format!("\"users\"\n{{\n{users}}}")
    }

    #[test]
    fn picks_the_most_recent_account() {
        let text = users(&[
            (A, "\"MostRecent\"\t\"0\"\n\"timestamp\"\t\"900\""),
            (B, "\"PersonaName\"\t\"1\"\n\"MostRecent\"\t\"1\"\n\"timestamp\"\t\"100\""),
        ]);
        assert_eq!(last_account(&text).as_deref(), Some(B));
    }

    #[test]
    fn copes_without_most_recent() {
        let (new, old) = ((A, "\"timestamp\"\t\"900\""), (B, "\"timestamp\"\t\"100\""));
        assert_eq!(last_account(&users(&[new, old])).as_deref(), Some(A));
        assert_eq!(last_account(&users(&[old, new])).as_deref(), Some(A));
        assert_eq!(last_account(&users(&[(B, "")])).as_deref(), Some(B));
        assert_eq!(last_account(&users(&[])), None);
    }

    #[test]
    fn converts_the_short_account_number() {
        assert_eq!(long_id(39_734_273).as_deref(), Some(A));
        assert_eq!(long_id(0), None);
    }

    #[test]
    fn finds_every_library() {
        let text = r#"
            "libraryfolders" { 
              "0"
              { 
                "path"  "C:\\Steam"
                "apps" 
                { "252950" "1" } 
              }
              "1" 
              { 
                "path"  "D:\\Games\\Steam"
              }
            }"#;
        assert_eq!(libraries_in(text), [PathBuf::from(r"C:\Steam"), PathBuf::from(r"D:\Games\Steam")]);
    }
}
