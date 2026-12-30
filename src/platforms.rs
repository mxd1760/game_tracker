//! User-defined platforms (#47): where a game lives, such as "Steam", "Switch"
//! or "Installed locally". No UI code here.
//!
//! The app ships with no platforms. Users create them by typing a name on a game,
//! and from then on the name is offered for other games.

use crate::game_listing::GameListing;

pub type PlatformId = i64;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Platform {
    pub id: PlatformId,
    pub name: String,
    /// Whether games on this platform can be started from this PC. When it's
    /// off (e.g. a console), the Play button and launch command are hidden.
    pub launchable: bool,
}

/// Every platform the user has created, sorted by name.
#[derive(Clone, Default, Debug)]
pub struct Platforms(pub Vec<Platform>);

impl Platforms {
    /// The platform with this name, ignoring case and surrounding spaces.
    pub fn find(&self, name: &str) -> Option<&Platform> {
        let name = name.trim().to_lowercase();
        self.0.iter().find(|p| p.name.to_lowercase() == name)
    }

    /// Whether the game could be started from this PC. True when it has no
    /// platforms (nothing says otherwise), or when any of its platforms is
    /// launchable. A name not created yet counts as launchable, since that's
    /// what new platforms default to.
    pub fn is_launchable(&self, game: &GameListing) -> bool {
        game.platforms.is_empty()
            || game
                .platforms
                .iter()
                .any(|name| self.find(name).is_none_or(|p| p.launchable))
    }

    /// Platform names the game isn't on yet, for suggestions while typing.
    pub fn available<'a>(&'a self, game: &GameListing) -> Vec<&'a str> {
        self.0
            .iter()
            .filter(|p| !game.has_platform(&p.name))
            .map(|p| p.name.as_str())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Platforms {
        Platforms(vec![
            Platform {
                id: 1,
                name: "Steam".into(),
                launchable: true,
            },
            Platform {
                id: 2,
                name: "Switch".into(),
                launchable: false,
            },
            Platform {
                id: 3,
                name: "Switch 2".into(),
                launchable: false,
            },
        ])
    }

    fn game_on(platforms: &[&str]) -> GameListing {
        GameListing {
            platforms: platforms.iter().map(|p| (*p).to_owned()).collect(),
            ..GameListing::from_title("G".into())
        }
    }

    #[test]
    fn launchable_unless_every_platform_says_no() {
        let c = catalog();
        assert!(
            c.is_launchable(&game_on(&[])),
            "no platform: nothing says otherwise"
        );
        assert!(c.is_launchable(&game_on(&["Steam"])));
        assert!(
            !c.is_launchable(&game_on(&["switch"])),
            "names match ignoring case"
        );
        assert!(
            c.is_launchable(&game_on(&["Switch", "Steam"])),
            "owned on both"
        );
        assert!(
            c.is_launchable(&game_on(&["Brand new"])),
            "new platforms default to launchable"
        );
    }

    #[test]
    fn suggestions_skip_platforms_the_game_has() {
        let c = catalog();
        assert_eq!(
            c.available(&game_on(&[])),
            vec!["Steam", "Switch", "Switch 2"]
        );
        assert_eq!(
            c.available(&game_on(&["SWITCH"])),
            vec!["Steam", "Switch 2"]
        );
        assert_eq!(c.find(" switch 2 ").map(|p| p.id), Some(3));
    }
}
