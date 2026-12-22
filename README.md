# Game Tracker Plans

- this game tracker project is about listing games and then highlighting information that would make me pick one or another to play like 
    - achievement information, 
    - personal rating, 
    - commitments or shows of interest from me or friends,
    - playtime
    - more individual statistics
    - combinations of other fields
- what should a 'game' be represented as
    - title
    - platform
    - launch command?
    - personal rating
    - time played
    - tags for other metadata
- what actions should a user be able to take
    - add game
    - edit game details/tags
    - play game
    - set game prioritization criteria
    - quickly list game priority based on given criteria
    - sync data to services like steam (so users don't have to manually update all their games)
- what tools should be used to build this project
    - rust
    - egui
    - sqlite
- what should wait for a version two
    - network connectivity (to chat with or compare games of friends)
    - plugins for adding specific tools either for individual games or custom behaviors

# Using Game Tracker

## Session timer

Turn it on in **⚙ Settings → Session timer** to get a **⏱ Start timer** button on each game. Stopping the timer
opens the log form with the time filled in. With **Start the timer when I press Play**, launching a game from the
app starts its timer for you. Game Tracker never watches other programs, so it can't tell when the game closes:
you stop the timer yourself.

## Platforms

A platform is where a game lives: a store, a console, or just "it's on this PC". Game Tracker doesn't come with a
list of platforms. You create them as you go: type a name in a game's **Platforms** box (in Edit, or when the log
dialog asks "Where do you play it?"), and from then on it's offered as a one-click choice for your other games.

Some ideas, depending on how you think about your library:

- **Stores and launchers:** Steam, GOG, Epic Games, itch.io, Xbox app
- **Consoles:** Switch, Switch 2, PlayStation 5, Xbox Series X, Steam Deck
- **Everything else:** Installed locally, Emulated, Browser, Mobile

Use as few or as many as are useful to you. "Console" can be a single platform if you don't care which one.

- A game can be on **several platforms**, for example if you own it on both Switch and Steam.
- In **Platforms** (top bar) you can rename or delete platforms, and turn off **Launch from this PC** for consoles.
  Games that are only on such platforms don't show the Play button or ask for a launch command.
- If you already used tags for this, **Turn a tag into a platform** moves every game with that tag over in one step.
- Search with `platform:steam`, or `platform:"switch 2"` for names with spaces. Clicking a platform on a game does
  this for you.

## Play status

A game's status says where you are with it: **Unplayed**, **▶ Playing**, **⏸ Paused**, **✔ Completed** or
**✖ Abandoned**. *Playing* means you're actively committed to it; *Paused* means started but not right now,
including when you're waiting on something. A completed game can still be played again.

- You don't have to set one. Without a status, Game Tracker guesses from the playtime: *Unplayed* if the game
  has no playtime or sessions, otherwise *Started*. Guesses are shown greyed out.
- Click the status on a game to change it, or pick it in **Edit**. The date it was set is saved with it
  ("since Dec 1, 2026"), and you can change that date in Edit, e.g. to when you really finished the game.
- The list shows the status as an icon next to the title.
- Search with `status:paused`. `status:unplayed` and `status:started` include games whose status is guessed.
- Right-click a game in the list to change its status without opening it.

## Grouping and hiding games

- **Group:** under the search box, pick *Status* or *Rating* to split the list into groups (Playing, Paused,
  Started, Unplayed, Completed, Abandoned; or ★ 10 down to *Not rated*). Click a group's header to fold it
  away. Games keep the chosen sort order inside each group, and the search still applies.
- **Hide:** right-click a game and choose **🚫 Hide from library** (also in the game's status menu), e.g. for
  tools, soundtracks or demos that came in with an import. Nothing is deleted: tick **Show hidden** under the
  search box to list hidden games again (greyed out), and right-click one to show it normally.
- The sort, grouping, folded groups and "Show hidden" are remembered between runs.

## Importing games

**📥 Import** (top bar) adds many games at once. Nothing is saved until you've reviewed the list.

- **Steam** reads Steam's own files on this PC and finds every *installed* Steam game, across all your Steam
  library folders. Each game gets the **Steam** platform, its Steam app id, a `steam://rungameid/…` launch command
  and a store link. You can also copy Steam's playtime into each game's earlier playtime. Games you own but haven't
  installed aren't found yet (that would need the Steam Web API). Nothing is sent anywhere.
- **Folder on this PC**: either *each subfolder is a game* (the main `.exe` is guessed and becomes the launch
  command), or *each file is a game*, for ROMs and disc images (`.iso`, `.rvz`, `.nsp`, …) that open in an emulator.
  Titles are cleaned up: `Super_Mario (USA) v1.2` becomes `Super Mario`.
- In the review step you can untick games, fix titles and change platforms. Games that look like ones you already
  have (same Steam app id, launch command or title) start unticked.

## Achievements

The **🏆 Achievements** page (top bar) holds two kinds of achievements:

- **Steam achievements.** **🔄 Check Steam** reads them for every game that has a Steam app id (games imported from
  Steam have one) from Steam's own files on this PC. They're as up to date as Steam's last sync, and nothing is sent
  anywhere. Re-checking adds new unlocks and keeps the dates already stored.
- **Personal goals** for games without clear end points, e.g. "Under 1:50 on Rainbow Road". Pick a game at the
  bottom of the page, add a goal (with an optional category such as *Time trial* or *Collection*), and tick it off
  when you've done it.

**Working on** keeps up to five games in view with their progress and next open goals. The charts show where your
unlocks come from (a radar chart by game or by category, this year or all time) and how many you unlocked each
month, with your best weekly streak in the tiles above.
