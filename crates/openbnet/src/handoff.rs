// SPDX-License-Identifier: GPL-3.0-or-later
//! Signing a game in as openbnet starts it, so the player sees no second
//! login. Every game has its own way; [`Handoff`] lists those openbnet
//! knows, and everything else in the crate goes through it.

use openbnet_core::install::Languages;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::SystemTime;

use openbnet_account::{Account, GameToken, License};
use openbnet_runner::running;
use openbnet_runner::login::{self, GameLogin};
use openbnet_runner::{Launch, Umu};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handoff {
    WorldOfWarcraft,
    DiabloIv,
    /// Any other Blizzard game: the license's code, such as `WTCG` for
    /// Hearthstone, and the game's name.
    Game { program: Program, name: &'static str },
}

/// A license's game code, short enough to copy around.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Program {
    code: [u8; 8],
    length: u8,
}

impl Program {
    fn new(code: &str) -> Option<Program> {
        let bytes = code.as_bytes();
        if bytes.is_empty() || bytes.len() > 8 || !code.is_ascii() {
            return None;
        }
        let mut program = Program { code: [0; 8], length: bytes.len() as u8 };
        program.code[..bytes.len()].copy_from_slice(bytes);
        Some(program)
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.code[..self.length as usize]).unwrap_or_default()
    }
}

impl std::fmt::Debug for Program {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Handoff {
    /// How a game on `license` of the game named `name` is signed in, if it
    /// can be: every Blizzard game is, with its license's code.
    pub fn of(license: &License, name: &'static str) -> Option<Handoff> {
        if license.program.eq_ignore_ascii_case("Fen") {
            return Some(Handoff::DiabloIv);
        }
        if license.program.eq_ignore_ascii_case("WoW") {
            // The game is told the license by its name.
            return (!license.name.is_empty()).then_some(Handoff::WorldOfWarcraft);
        }
        Some(Handoff::Game { program: Program::new(&license.program)?, name })
    }

    /// Whether some license for `product` would be signed in: any game's.
    pub fn may_be(product: &str) -> bool {
        !product.is_empty()
    }

    /// What the login server calls the game.
    pub fn program(self) -> String {
        match self {
            Handoff::WorldOfWarcraft => "WoW".to_owned(),
            Handoff::DiabloIv => "Fen".to_owned(),
            Handoff::Game { program, .. } => program.as_str().to_owned(),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Handoff::WorldOfWarcraft => "World of Warcraft",
            Handoff::DiabloIv => "Diablo IV",
            Handoff::Game { name, .. } => name,
        }
    }

    /// On the Play button while its sign-in window is open.
    pub fn prompt(self) -> &'static str {
        prompt_for(self.name())
    }

    /// What `product` is started with, where its own configuration says
    /// `own`.
    fn arguments(self, product: &str, own: Vec<String>) -> Vec<String> {
        let product = &openbnet_install::identifier(product);
        match self {
            // Its own matter: those of the Anniversary realms say which
            // game this is.
            Handoff::WorldOfWarcraft => [own, login::wow_arguments(product)].concat(),
            Handoff::DiabloIv => [own, login::diablo4_arguments(product)].concat(),
            Handoff::Game { .. } => [own, login::game_arguments(product)].concat(),
        }
    }

    /// Whether the game, started at `since`, wanted another sign-in. Only
    /// known for World of Warcraft and Diablo IV, from their logs.
    fn refused(self, exe: &Path, since: SystemTime) -> bool {
        match self {
            Handoff::WorldOfWarcraft => login::wow_refused_login(exe, since),
            Handoff::DiabloIv => login::diablo4_refused_login(exe, since),
            Handoff::Game { .. } => false,
        }
    }
}

/// A license for a game whose game account is made when it is first
/// played, so that the account has none yet: the code and region the
/// official client signs it in with, from its own log. `region` is the
/// client's (`US`), for the games that go by it.
pub fn unbound_license(product: &str, region: &str) -> Option<License> {
    let (program, region) = match product {
        "gryphon" => ("GRY", "GLOBAL"),
        "w1r" => ("W1R", "GLOBAL"),
        "w2r" => ("W2R", "GLOBAL"),
        // The Outer Worlds 2, of Xbox Game Pass: `ARK:retail region=GLOBAL
        // unbound` in the official client's log.
        "ark" => ("ARK", "GLOBAL"),
        "rtro" => ("RTRO", region),
        // The test realm of Diablo II: Resurrected, for those who have it.
        "osit" => ("OSI", region),
        _ => return None,
    };
    Some(License {
        program: program.to_owned(),
        title: None,
        name: String::new(),
        region: region.to_owned(),
        game: String::new(),
        status: None,
        key: format!("{program}-{region}"),
    })
}

/// "Sign in to Hearthstone", made once for each game and language and kept.
fn prompt_for(name: &str) -> &'static str {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static MADE: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let mut made = MADE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    let prompt = t!("Sign in to {name}", name = name);
    made.entry(prompt).or_insert_with_key(|prompt| Box::leak(prompt.clone().into_boxed_str()))
}

/// What there is for signing a launch in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// openbnet was installed without the helper program.
    NoHelper,
    /// The user has to sign in first.
    NoToken(PathBuf),
    Token(PathBuf, GameToken),
    /// The login server has none for this game.
    NotGiven,
    /// There is no telling, for example because the login server cannot be
    /// reached or the keyring stayed locked.
    Failed(String),
}

/// Gets `handoff` a login for one launch, over the network.
pub fn find(account: &Account, data_dir: &Path, handoff: Handoff) -> Found {
    match login::install_helper(data_dir) {
        None => Found::NoHelper,
        Some(helper) => match account.game_token(&handoff.program()) {
            Ok(None) => Found::NoToken(helper),
            Ok(Some(token)) => Found::Token(helper, token),
            Err(error) if error.is_refusal() => Found::NotGiven,
            Err(error) => Found::Failed(error.to_string()),
        },
    }
}

/// Everything for signing one launch in. `Debug` does not show the token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub handoff: Handoff,
    pub helper: PathBuf,
    pub token: GameToken,
    /// The license to play on.
    pub license: License,
}

impl Login {
    fn for_game(&self, data_dir: &Path) -> GameLogin {
        match self.handoff {
            Handoff::WorldOfWarcraft => GameLogin::world_of_warcraft(
                self.helper.clone(),
                data_dir,
                self.token.secret().to_owned(),
                &self.license.name,
                &self.license.catalog_region(),
            ),
            Handoff::DiabloIv => GameLogin::diablo4(
                self.helper.clone(),
                data_dir,
                self.token.secret().to_owned(),
            ),
            Handoff::Game { program, .. } => {
                // A license of no region, such as StarCraft's, is global.
                let region = Some(self.license.catalog_region())
                    .filter(|region| !region.is_empty())
                    .unwrap_or_else(|| "GLOBAL".to_owned());
                GameLogin::game(
                    program.as_str(),
                    self.helper.clone(),
                    data_dir,
                    self.token.secret().to_owned(),
                    &self.license.name,
                    &region,
                )
            }
        }
    }
}

/// A game that was started.
#[derive(Debug)]
pub struct Game {
    child: Child,
    exe: PathBuf,
    /// Its programs, of this start of it.
    programs: running::Programs,
    started: SystemTime,
    login: Option<Login>,
}

/// Starts `product` as `launch` says, signed in with `login`. `languages` are
/// those it is installed in, and `root` is its folder.
pub fn start(
    umu: &Umu,
    mut launch: Launch,
    product: &str,
    root: &Path,
    data_dir: &Path,
    languages: Option<&Languages>,
    login: Option<Login>,
) -> Result<Game, openbnet_runner::Error> {
    let started = SystemTime::now();
    // Each start is told from the others in the folder by a tag of its own.
    let programs = running::Programs::new(running::folder_of(root, &launch.exe));
    launch.options.env.push((running::TAG.to_owned(), programs.tag.clone()));
    let child = match &login {
        Some(login) => {
            let own = std::mem::take(&mut launch.args);
            launch.args = login.handoff.arguments(product, own);
            let mut request = login.for_game(data_dir);
            if let Some(languages) = languages {
                request = request.languages(&languages.text, &languages.speech);
            }
            umu.launch_signed_in(&launch, &request)?
        }
        None => umu.launch(&launch)?,
    };
    Ok(Game {
        child,
        programs,
        exe: launch.exe,
        started,
        login,
    })
}

impl Game {
    /// The programs of this start of the game.
    pub fn programs(&self) -> &running::Programs {
        &self.programs
    }

    /// Waits until the game ends and returns its exit status, and whose login
    /// was not accepted, if so.
    pub fn wait(self) -> (Result<i32, String>, Option<Handoff>) {
        let status = self.programs.wait(self.child);
        let status = status
            .map(|status| status.map_or(0, |status| status.code().unwrap_or(-1)))
            .map_err(|error| error.to_string());
        let handoff = self.login.map(|login| login.handoff);
        let refused = handoff.filter(|handoff| handoff.refused(&self.exe, self.started));
        (status, refused)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use openbnet_runner::UmuSource;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    pub fn license(program: &str, name: &str, region: &str) -> License {
        License {
            program: program.to_owned(),
            title: None,
            name: name.to_owned(),
            region: region.to_owned(),
            game: "Example".to_owned(),
            status: None,
            key: format!("{program}-{name}-{region}"),
        }
    }

    #[test]
    fn only_games_with_a_known_way_are_signed_in() {
        let of = |program, name| Handoff::of(&license(program, name, "US"), "Example");
        assert_eq!(of("WoW", "WoW1"), Some(Handoff::WorldOfWarcraft));
        assert_eq!(of("WoW", ""), None);
        assert_eq!(of("Fen", ""), Some(Handoff::DiabloIv));
        let hearthstone = of("WTCG", "").unwrap();
        assert_eq!(hearthstone.program(), "WTCG");
        assert_eq!(hearthstone.prompt(), "Sign in to Example");
        assert_eq!(hearthstone.arguments("hsb", vec!["-launch".to_owned()]), ["-launch", "-uid", "hs_beta"]);
        assert_eq!(hearthstone.arguments("lazr", Vec::new()), ["-uid", "lazarus"]);
        assert_eq!(of("", ""), None);
        let own = vec!["-sso".to_owned(), "-launch".to_owned()];
        let diablo = Handoff::DiabloIv.arguments("fenris", own);
        assert_eq!(diablo, ["-sso", "-launch", "-uid", "fenris"]);
    }

    /// Stands in for `umu-run`: keeps its arguments and the request, and
    /// plays a game that writes `log`.
    fn fake_umu(dir: &Path, log: &str) -> Umu {
        let path = dir.join("umu-run");
        let script = format!(
            "#!/bin/sh\necho \"$@\" > '{0}/args'\ncp '{0}'/data/launch/login-*.json \
             '{0}/request' 2>/dev/null\nmkdir -p '{0}/Logs'\necho '{log}' > \
             '{0}/Logs/Connection.log'\nexit 3\n",
            dir.display()
        );
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        Umu { source: UmuSource::System, path }
    }

    fn play(dir: &Path, log: &str, login: Option<Login>) -> (Result<i32, String>, Option<Handoff>) {
        let launch = Launch {
            exe: dir.join("Wow.exe"),
            args: vec!["-from-the-config".to_owned()],
            proton: "GE-Proton".to_owned(),
            game_id: "umu-wow".to_owned(),
            prefix: None,
            log: None,
            options: Default::default(),
        };
        fs::write(&launch.exe, "").unwrap();
        let data_dir = dir.join("data");
        let languages = Languages { text: "deDE".into(), speech: "frFR".into() };
        let game = start(&fake_umu(dir, log), launch, "wow", dir, &data_dir, Some(&languages), login).unwrap();
        game.wait()
    }

    fn login(data_dir: &Path, token: GameToken) -> Login {
        Login {
            handoff: Handoff::WorldOfWarcraft,
            helper: data_dir.join("helper.exe"),
            token,
            license: license("WoW", "WoW2", "PTR"),
        }
    }

    const REFUSED: &str = "external challenge received";

    #[test]
    fn the_chosen_license_is_passed_to_the_game() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();
        let token = GameToken::parse("EXAMPLE-TOKEN-FOR-ONE-LAUNCH").unwrap();
        fs::write(data_dir.join("helper.exe"), "").unwrap();
        let login = login(&data_dir, token);
        assert!(!format!("{login:?}").contains("EXAMPLE-TOKEN"));
        let ended = play(dir.path(), "logon completed", Some(login));
        assert_eq!(ended, (Ok(3), None));
        let args = fs::read_to_string(dir.path().join("args")).unwrap();
        assert!(args.contains("helper.exe") && !args.contains("EXAMPLE-TOKEN"), "{args}");
        let request = fs::read_to_string(dir.path().join("request")).unwrap();
        for part in ["WoW2", "\"XX\"", "-launcherlogin", "-from-the-config", "EXAMPLE-TOKEN"] {
            assert!(request.contains(part), "{part}");
        }
        for part in ["\"LOCALE\":\"deDE\"", "\"LOCALE_AUDIO\":\"frFR\""] {
            assert!(request.contains(part), "{part}");
        }
    }

    #[test]
    fn a_refused_login_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(data_dir.join("helper.exe"), "").unwrap();
        let token = GameToken::parse("EXAMPLE-TOKEN-FOR-ONE-LAUNCH").unwrap();
        let ended = play(dir.path(), REFUSED, Some(login(&data_dir, token)));
        assert_eq!(ended.1, Some(Handoff::WorldOfWarcraft));

        // Started without a login there was nothing to refuse.
        assert_eq!(play(dir.path(), REFUSED, None).1, None);
        let args = fs::read_to_string(dir.path().join("args")).unwrap();
        assert!(args.contains("Wow.exe -from-the-config"), "{args}");
    }
}
