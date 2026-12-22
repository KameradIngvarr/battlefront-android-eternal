# Mods

Battlefront Eternal installs mods made for the two games beside the player's
prepared library and never changes the library itself. With every mod off,
or with "Classic only" on, the game is the unmodded game. Mods are data: no
program, library or command script from a mod is ever run or installed, and
a mod's mission scripts run only in the game's own script host.

This page describes what is implemented. The code is in
`rust/bfe-desktop/src/mods/` (detection and installation) and
`rust/content/src/mods.rs` (the records shared by the client and the server).

## What a mod can be

The game works out what a mod is from its files; the player picks an archive
or a folder and nothing more.

| Kind | How it is recognised |
| --- | --- |
| Add-on map, 2005 game | A folder holding `addme.script` with a `data/_lvl_pc` tree beside it (its `mission.lvl`, world folder, own sides and sounds), at any depth of the archive or folder |
| Add-on map, 2004 game | The same layout with `Data/_LVL_PC`; told apart by its compiled scripts |
| Replacement | Files laid out like the game's own `data/_lvl_pc`: `side/`, `fpm/`, `sound/`, `movies/`, `load/`, `shell/`, a map's own folder (`tat/tat2.lvl`), or a shared archive such as `common.lvl` or `ingame.lvl`, under a `_lvl_pc` folder, in a bare tree, or loose (a loose world of a stock planet, such as `spa_sky.lvl` or `tat2_prop.lvl`, goes to its planet's folder) |
| Companion add-on script | A folder holding `addme.script` with no game data of its own. The script stays with the mod. A replacement `shell.lvl` can supply the mission list. A script alone has no maps to prepare. |
| Shader Patch, or its effects presets | Its `shader patch.yml`, its `data/shaderpatch/` folder or `.spfx` presets, alone or with a mod: kept for the look they give (the renderer carries it); its programs are left out |

Names are matched without regard to case, as the games' own loader does.
Which game a mod is for comes first from its compiled scripts (the 2004
game's are Lua 4.0 chunks, the 2005 game's Lua 5.0), then from file names
only one game has (`ingame.lvl`, `fpm/` for the 2005 game; the language
folders of `common/` and `shell/` for the 2004 game), then from the
archive's own name. A mod whose files say neither is treated as a 2005 mod
and the player is told so.

When a main add-on or replacement is present, folders marked with the
word `Optional` (such as `z-OPTIONAL FILES-`) are skipped before looking for
scripts, add-ons or replacements. This keeps a substitute add-on script or
an overlay for a particular map from changing the whole game. The install
sheet names the skipped choices. Files needed by an explicit options
manifest remain available. A standalone mod still works inside a folder
marked `Optional`.

An add-on's own sides, sounds and loading pictures belong to its own
missions and replace nothing. Battlefront Eternal draws its own menus.
For the 2005 game it reads `shell.lvl` for the mission list, including the
Unofficial v1.3 Patch era and mode tables. A replacement shell can expose
missions from the game's own `mission.lvl` without adding a map folder.
Preparation writes those missions to both the mod receipt and the
`missions.json` overlay after recording their setup. An add-on can supply
its own era and mode names through its mission list's `change` table.

### Refused, with the reason

- A mod that replaces the game's own program (`BattlefrontII.exe`,
  `Battlefront.exe`) or works by loading a library into it: any `.asi`; a
  library under a name the game loads in place of a system one (`d3d8`,
  `d3d9`, `d3d10`, `d3d11`, `dxgi`, `ddraw`, `dinput`, `dinput8`, `dsound`,
  `winmm`, `version`, `xinput1_3`, `msacm32`, `wininet`, `opengl32`, and the
  game's own `binkw32`, `eax`, `unicows`, `steam_api`, `galaxy`,
  `galaxypeer`, `mss32`) anywhere in the mod; or any library (`.dll`, `.so`,
  `.dylib`) in a folder where the game's program would be: the top of the
  mod, a `GameData` folder, or the folder holding a `data/_lvl_pc` tree or an
  `addon` folder. The Shader Patch's own library, in the folder holding its
  `shader patch.yml`, is left out instead: it is never loaded.
- An installer program of a kind not read here (other Inno Setup packages, NSIS,
  InstallShield, WiX, a Windows Installer `.msi`), named when the program
  says what it is: the player is asked for the `.zip` or `.7z`, or to run the
  installer into an empty folder (not the game's) and add that folder; for an
  NSIS installer, to unpack it with 7-Zip into an empty folder. A damaged
  installer (a number that does not fit the file) is refused as damaged.
- An archive that fails the content-pack rules: a path that leaves the
  archive (`..`, an absolute path, a drive letter), a Windows device name, a
  link or special file, an encrypted entry, two paths that differ only in
  case, more than 100,000 files or more than 16 GB unpacked.
- A mod for a game the player has not prepared yet (prepare the game first).
- An archive or folder holding no file either game reads. When it holds
  another archive, the player is asked to unpack that first.

The [inno-data reader](https://github.com/centrevilletech/inno-data) handles
legacy Inno packages with a single unconditional application tree. The
desktop checks the full file list, rejects alternative destinations, and
checks the extracted tree against the inventory in a private staging folder.
Cancelling during extraction removes partial output. A Dark Times II ZIP
uses `RisingSon.exe` alone. Its separate r129 installer is skipped with a
notice so it cannot overwrite the current patch.

Any other program file in a mod (a separate tool's own folder with its
program and libraries, a launcher, a batch file) is left out of the install,
and the player is told how many were left out.

## Installers are opened, never run

`installer.rs` reads a Windows program's headers as data (nothing in it is
run, under any system) to find the archive an installer carries:

- A Paquet Builder package: after the raw data of the program's last section
  come `PB`, the length of the 7z archive that follows (8 bytes, little
  endian), the length of the whole file less any signature, then the 7z
  archive and a small second 7z of the installer's own window files. Every
  number must fit the file and the 7z start header's CRC must hold, or the
  installer is refused as damaged.
- A 7-Zip self-extractor: a 7z signature with a valid start header within
  64 KiB after the program.
- A WinRAR self-extractor: a RAR signature within 64 KiB after the program;
  the RAR archive is read as any other (`rar.rs`, which looks up to 32 MiB
  into the file for it).
- A ZIP self-extractor: a ZIP local header within 64 KiB after the program
  and an end record ending the file. Its offsets may count from the program's
  start or from the archive's: when the directory is not where the end record
  says, it is taken to end where the end record starts, as Info-ZIP's reader
  does.
- An installer whose files come beside it: a program ending with its own
  tools' zip, an 8-byte length and `BF2RPAK1`. It holds no mod files; its
  parts are plain 7z archives in the same download (`.bin` files that end
  with a `BF2RBIN1` description: title, version and optional extras packed
  after the archive). A part is known by that description whether it comes
  beside its installer or alone.

An extra packed after a part is installed only when it is the Shader Patch
(a 7z holding `shader patch.yml` at its top): its settings file, any effects
preset beside it (`*.spfx`) and its `data/shaderpatch/` folder join the
part's files, for the renderer to carry the look they give. Its programs
(`d3d9.dll`, `d3dcompiler_47.dll`, its own installer and redistributables)
are never installed or loaded; the block holding them is skipped unread.
Files in `data/shaderpatch/` are never taken as replacements of the game's
own. Any other extra is not installed, with a note.

The archive is read through a window over the program file, so nothing is
copied. Its paths are the game folder's (`GameData`): `addon/...`,
`data/_lvl_pc/...`. The mod is named by the installer's own title (its
version resource's product name, or the part's description).

A download holding installers or part archives and no game files of its own
(a zip of several installers with a manual, say) is a package: each installer
or part is a layer, ordered by the part number in its name (`Part 2`,
`part_3`), else by name. A part may be a 7z, ZIP or RAR archive or any
installer read here; a ZIP is listed from the end of its bytes, a RAR (or a
WinRAR self-extractor) from a copy in the system's temporary folder, removed
right after. A RAR in several volumes inside a download is refused: the
player unpacks the download first. An installer inside an archive is first read without
writing it (its first 8 MB and last 16 MB, plus a 7z archive's header
wherever it lies and the 32 MB after the archive, where a part's extras are,
kept while the archive streams past), and at install it is copied out once
into the staging folder, unpacked and deleted.

Each layer unpacks into `mods/<id>/parts/<part>-<order>/`. `source/` is laid
out from the layers by hard links (copies on a drive without them): a later
layer's file replaces an earlier one and each folder and file keeps the
spelling it was first given, as running the installers in order on Windows
would leave the game folder. Shortcuts, a screen size setting or other
changes an installer makes outside its files are not copied; the mod's notes
say so.

7z archives unpack one block at a time on one thread (the multi-thread LZMA2
reader would hold whole chunks in memory), straight to disk. Before a block
is decoded, its memory need is worked out: for each LZMA or LZMA2 coder the
smaller of its dictionary and its block's unpacked size (the decoder's window
only grows as far as its output), plus a PPMd coder's model size. A need over
4 GB is refused, and the memory is reserved first so a machine that cannot
spare it gets a plain message instead of failing midway. A block whose files
are all left out (a separate tool's programs, often packed with the `BCJ2`
filter) is never decoded.

### Packages in several downloads

A catalogue entry may list `parts`, each with a name and the file names it
is published under (the installer, or a part archive's own name inside a
download), and optionally an `identify` block (below). The entry's own
`file_names` may name a download that holds several parts.

- A file found in Downloads installs as its entry's mod with every other
  download of it found beside it whose parts are known, the latest release to
  arrive first (a release arrives with the latest of its files, a download
  that says none on its own; a file arrives at the later of when it was made
  there and last written); a download whose parts are all given already is
  not opened, and one of another release than the chosen file's (when both
  say theirs) is passed over. Release numbers are never ordered: they follow
  no one format (the November 2026 parts say `231126`, day first).
- A part is known by its identities, not by a number: the part number its
  package gives it (its title, an installer's product name, or its name),
  its archive's name in the package, and, for an add-on its package does
  not number (a DLC), the catalogue part that knows it (a listed name, its
  title's words, a name pattern). The record keeps the catalogue's name for
  each part it knows (`listedAs`). A part two downloads both give (one
  identity in common) is taken from the one the player chose.
- Parts are laid out in package order: at the part number the package gives,
  else at the place of the catalogue part the part is listed as. A part the
  catalogue does not list installs too, and an add-on whose place a
  package's own part takes goes after it: a later package with a part 4 of
  its own keeps the DLC listed fourth as part 5, so the catalogue never needs
  renumbering. The catalogue's part names only word the note on parts still
  missing.
- A package's parts say their release (`Version` in a part's description).
  The record keeps each part's release and archive name, and as
  `package_version` the release the given parts say (the chosen download's
  first, else the one the kept parts say). When main parts disagree, the
  manager and server wait for matching parts before preparing the update.
  Optional add-ons can carry their own versions.
- Parts installed before stay unless a new part replaces them (an identity
  in common): their `parts/` folders are linked into the new install and the
  whole is laid out again, whatever order the parts arrived in. So a new
  release of the main package, given alone, keeps an installed DLC, and the
  record says so ("Kept from your installed copy: Umbara DLC.").
- The record keeps each part (number, order, file, kind, title, size,
  SHA-256, release, archive, catalogue name) and the entry's part names; the
  manager lists the parts still missing and the mod's notes name them. The
  mod prepares on its own once no part is missing, else when the player
  chooses PREPARE.

## Archive formats

| Format | Support |
| --- | --- |
| Folder | Read in place |
| ZIP | Stored, Deflate and LZMA entries, ZIP64 |
| 7z | Read with `sevenz-rust2` (Apache-2.0, pure Rust): LZMA, LZMA2, Deflate, PPMd |
| RAR | RAR 1.5 to 4.x and RAR 5, solid archives and multi-part sets (every part in one folder; any part can be added), read with `rar-reader` (BSD-2-Clause, safe Rust, a port of libarchive's readers). A password-protected archive, and a link inside one, are refused in plain words |

## On disk

Under the user data folder (a server's data folder for `bfeserver`):

- `mods/<id>/source/`: the mod's files as its author published them, less any
  program file.
- `mods/<id>/bfe-mod.json`: the record: id, name, version, authors, game,
  kinds, source and page addresses, the archive's SHA-256 and size, licence,
  description, the add-on folders and replacement roots found, the missions
  it adds, the files it replaces and the problems found.
- `mods/state.json`: which mods are on, in which order (a later mod wins a
  file two mods replace), and "Classic only", for the default profile and
  per profile where one differs. It is not written while no mod is
  installed, so a profile at its defaults stays byte for byte as it was.

An install unpacks into a staging folder and moves it into place at the end:
a cancel or a failure leaves nothing behind and keeps an earlier install of
the same mod. Installing the same archive again reuses its folder; another
mod with the same name gets a numbered id. Removing a mod removes its folder
and its place in `mods/state.json`, nothing else.

Two enabled mods that replace the same file are listed as a conflict with
the order that decides it; nothing is guessed.

## Preparation beside the library

A 2005 add-on map is prepared by the same tools that prepare the game, into
`mods/<id>/prepared/<generation>/`; the prepared library is read and never
written. `tools/prepare.py --mod` (`tools/zero_mod2.py`) is given the mod's
add-on folders (`BFE_MOD_ADDONS`), the mod's folder to write
(`BFE_CONTENT_DIR`) and the prepared library (`BFE_BASE_CONTENT`), and:

1. runs each add-on's `addme` script as the game's shell does (the script
   recorder's `addon` command) and keeps the missions it lists for Instant
   Action or multiplayer that its own `mission.lvl` holds and that it declares
   with `AddDownloadableContent`. The map, era and mode names come from the
   game's mission list and the add-on's own text, as the game shows them;
2. leaves out, with the reason, a mission whose map has the name of one of the
   game's own maps, and one its `mission.lvl` does not hold;
3. records each mission's setup from the add-on's `mission.lvl` (add-ons carry
   their own copies of the shared mode scripts) and runs the game's own map,
   effects and army steps for them. A mission's `dc:` files are the add-on's;
   an army it reads with `dc:` is the add-on's own even when one of the game's
   has the same name. An army of the game's that the library already holds
   with every class the mod's missions ask for is not prepared again;
4. removes the files it wrote that the library holds byte for byte at the same
   place (the game's own voice-over streams, for example): a battle reads the
   mod's folder over the library, so the same bytes are read either way.
   A changed sound bank or stream keeps both its index and its data, even
   when only one changed. A typical add-on map comes to 50 to 100 MB.

Each step's products land in a working folder of its own and are moved into
the mod's folder when the step ends; `.prepare-mod.json` records the finished
steps, the missions and the problems found. The client runs the tools into
`<generation>.work` and renames it to `<generation>` once the run is complete,
so a stopped or failed run is taken up where it was by the next one, and only a
complete folder is ever played. A new generation of the tools prepares the mod
again. Progress is reported per step with the time left from the steps the run
has finished; a cancel stops the tools and every program they started.
Installing an add-on map prepares it straight away; a failed preparation
keeps the install and its reason, and a cancelled first install leaves nothing.

Battlefront II generation 22 adds meshes requested by mission scripts,
flyer route groups and ordered skin requests. Upgrading from generation 21
rebuilds the six stock space maps and their mission effects. It keeps ground
maps, armies and enhanced audio. Prepare the game library first, then
prepare its mods again so they can use the new files.

Battlefront II generation 21 rebuilds the stock maps, armies, first-person
models, shared interface and mission effects. The migration keeps completed
audio enhancement, movie and reticle steps. Keep the original game available
during preparation and rebuild installed mods against the refreshed library.
A server and its players need matching gameplay data, including the selected
mission's navigation graph and changes to bot behavior.

A Battlefront II mod can keep a map description while borrowing the game's
vertex and index files. These files must come from the same preparation
generation. If an enabled mod was prepared for another generation, the client
names it at the main menu and plays Battlefront II in Classic mode. In
**Mods > Installed**, choose **Prepare Again** for each mod marked **Out of
Date**, or turn those mods off. Once all enabled mods are compatible, the
saved load order and options take effect again. This leaves the Classic only
switch and Battlefront (2004) alone. A dedicated server with Battlefront II
in its rotation asks the operator to run `bfeserver mods prepare <id>`
before hosting. Joining a modded server still requires compatible files.

A 2004 add-on map is prepared the same way by `tools/zero_mod1.py` (the same
`prepare.py --mod`, with the 2004 game's profile and its prepared library as
`BFE_BASE_CONTENT`). The run sees the game and the mod's add-ons only: add-ons
the player installed in the game's folder are left out of it. It lists the maps
each `addme` script appends, leaves out with the reason one that has the name of
one of the game's own maps or needs a file neither the add-on nor the game has,
and runs the game's own catalog, army, map and effects steps for the rest. An
army its missions read with `dc:` is prepared from the add-on, and so is one
the library lacks; an army no team plays (an add-on's air traffic, its locals)
may come out without soldiers. The mod's folder then gets the library's menu
catalog (`common/shell/shell.json`) listing only the mod's maps, a flyover only
when its movie is listed, and the library's sound index with the mod's entries.

Replacement mods (sides, sounds, interface, loading screens, loose worlds,
scripts and extra localization archives) are prepared the same way beside the
library. `prepare.py --mod` receives a JSON map of normalized replacement
targets to extracted source files (`BFE_MOD_REPLACES`), builds a temporary
virtual `GameData` tree that overlays those files onto the game's archives
without touching the game folder or the library, runs only the affected steps
into the mod's folder, merges any extra localization (`Locl`) archives, drops
byte-identical library copies, and for pure replacement mods prunes shared
manifests (`audio/index.json`, `firstperson/manifest.json`,
`common/hud/presentation.json`, `common/shell/load2.json`,
`common/common.json`, `common/shell/shell.json`, `missions.json`) down to
their changed entries so multiple mods compose cleanly. Archives that do not
take effect in this engine (for example 2005 `shell.lvl` menus) are recorded
in the mod's problems list without failing the rest of the mod.

### What a mod run does that the game's own run does not

An add-on's missions use the game the way the game loads them, so the run
gives the steps what the game would have loaded:

- An army a mission reads both from the game (`SIDE\tur.lvl`) and from its
  add-on (`dc:SIDE\tur.lvl`) is handed to every step as one archive of the
  two, the add-on's last, as a later definition of a class replaces an
  earlier one in the game.
- The add-on's armies take their parent classes, and the animation banks
  their soldiers name, from the game's armies the missions read: the game
  keeps one table of loaded classes and banks.
- Their classes are written in lower case, as the engine names a mission's
  classes (the game matches them without regard to case).
- A vehicle the add-on's map places whose model no archive the missions read
  holds is left out: the game creates no object of a class it has not loaded.
- A surface whose texture no archive the missions read holds (Ancient Research
  Facility borrows two of the game's Kamino and Hoth textures without loading
  those worlds) is drawn untextured by the game; the run gives it a plain white
  texture (`bfe_untextured`), which draws the same, since the renderer's surface
  shaders are those the game's own maps need. On an unchanged library world,
  the same bare surface keeps its original material. The importer also
  preserves generated image names when the PNG matches, even if the new
  mission reads fewer side archives. This keeps a change in the texture
  count from displacing another mod's version of Hoth.
- An added mission that shares a library world keeps that world's flight
  limits, named layers, script-controlled objects and asteroid models.
  Preparation assigns a separate map ID if the mission changes the sky,
  loads another world or an add-on's shared core archive, expands the
  flight area, adds an asteroid model or takes control of another static
  prop. Each copy retains the original layer names, so the mission can
  select its layers without changing the other battles on that map.
- A soldier model rooted at another dummy than DummyRoot (an older export's
  GroundDummy, in the place the game's soldier skeletons keep DummyRoot) has
  that root named DummyRoot, so it is built and animated as the game's own.

## Playing a mod's missions

A finished prepared folder is a complete content root in the library's own
shape (`prepared/<generation>/swbf2/.content` for the 2005 game, the folder
itself for the 2004 game). Preparation keeps the mod's own sound banks and
looks up each mission by script and then by map in `audio/index.json`.
It links the selected banks, their streams and the other library files the
missions need. Shared Enhanced audio is linked only for compatible banks,
excluding replaced streams. Where hard links fail, required files are copied
and the library's optional Enhanced files stay in the library.
A 2005 root carries its own `missions.json` listing the mod's missions, a 2004
root its own menu catalog listing the mod's maps.

- Instant Action lists the maps of every enabled, prepared mod with the game's
  own, each under its mod's name with its authors, its missions playable as the
  mod's record says. The game's own list is unchanged. A map the library lacks
  that two mods offer is listed as the later one's alone (its eras, modes and
  missions), as it is played.
- A battle is played from the library with every enabled, prepared mod that
  changes it laid over it in the player's load order (`battle_content_root`;
  the order of `mods/state.json`, a later mod winning a file two mods both
  write): each mod that replaces game files or has options, and the mods with
  missions on the battle's map. On a map of the library each of those lays
  its own files of the map over the library's and brings its missions. A mod
  that makes the map over (its `map.json` differs from the library's in the
  world, any key but the missions, world layers, classes and textures, or a
  file of the map's own folder is not the library's) plays its world: its
  `map.json` and its lists of classes, vehicles and HUD pictures as they are,
  with its keys, entries and order and nothing of the library's it left out.
  The last such mod in load order has the map whole, as the game takes a
  map's world whole from the last mod that replaced it, and no earlier one's
  files of the map are laid. Each mod adding missions there, before or after
  it, adds over that world (or the library's) what of its `map.json` and
  lists differs from the library's, entry by entry: its missions, world
  layers, classes and textures. A world file a mod brings as the library has
  it is passed over, so the world that plays stays; and
  a bank's sound settings a mod made for its own missions there
  (`audio/<bank>/sound.json` without a `bank.bin`) add what they name to the
  bank's, whose sound stays the library's or an earlier mod's. A map the
  library lacks is played whole by the last mod that offers it, and no
  other mod's files of that map are read. That mod alone, with neither
  replacements nor options, plays from its own root, which holds the same.
  An online battle does the same with the server's mods in the server's order
  (`session_battle_root`).
- The composed root is cached under `mods/.overlay/`: hard links to the
  library's files for the battle's map, then each mod in order. A mod
  prepared as a root of its own names its own files in its receipt
  (`overlayFiles`), so the library's files linked into its root never undo an
  earlier mod. A folder without that list is read whole: all of it is the
  mod's (a file it holds as the library has it puts back what an earlier mod
  changed), but for a root of its own (it holds the library's preparation
  receipt), where the files the library has byte for byte are left out.
  Shared manifests (`audio/index.json`,
  `common/hud/presentation.json`, `common/shell/load2.json`,
  `common/common.json`, `common/shell/shell.json`,
  `firstperson/manifest.json`, `missions.json`) are merged entry by entry with
  what of each mod's differs from the library's. A side's `units.json` merges
  its list of pictures name by name, so a model one mod brings finds its
  pictures over another mod's side, and takes its units, skeleton and other
  parts whole from the last mod whose own differ from the library's (a skin
  pack that leaves the units as the library has them keeps an earlier mod's
  units). A shared manifest that is no JSON object is taken whole, as any
  other file, and the battle still plays. A folder's lists of
  compressed twins (`ktx2.json`) merge the same way, the library's first, and
  keep an entry only where its PNG and its twin come from the same list of
  files (a mod's own, or an option's extra overlay of them) or both from the
  library: each texture shows the picture of the last mod that changed it,
  never another's twin of it. A list whose `files` is no object is left out,
  and an entry naming no twin, or a name that is no file of the folder, is
  dropped: that texture loads from its PNG.
- The first-person animations are composed bank by bank, each bank from the
  last mod whose version of it differs from the library's, written with its
  samples into one new `anims.bin` of at most 512 MB. A mod's bank with a clip
  reaching past its samples is left out, and a bank that would pass the limit
  plays the library's (none when that does not fit either): the other banks
  and mods still play. When two mods have text tables of their
  own for one language, they are merged word by word into
  `common/hud/core/mods/<language>.json`, a later mod's words over an
  earlier's.
- Enhanced sound is put together item by item. Each sample of a bank comes
  from the last mod that has the bank's sound (its `sound.json` or
  `bank.bin`; a mission's sound settings beside them leave the samples as
  they were). If that mod has no Enhanced version, its original sample plays. Each stream comes from
  the last mod that has that stream, the same way. What no mod replaced keeps
  the library's, and a mod's Enhanced version made with the library's sound
  never brings back a sample or stream another mod replaced. The files are
  hard links only: a bank whose files cannot be linked plays its Classic
  sound. The base library is never modified.
- `mods/.overlay/` keeps the eight roots used last (a root used again counts
  as just used). A battle holds the root it is played from, from the moment
  it is composed until the battle ends (`hold_overlay`, an advisory shared
  lock on the root's `.overlay-hold`, which names the composition the ready
  marker names, so a lock on a root that has since been replaced holds
  nothing; other processes honour it too): neither the trim nor the prune
  after a mod is prepared or removed takes it away, and the shell holds the
  roots it reads its menus from the same way. A root is built in a work
  folder of its own (`.work-<map>-<process>-<n>`, locked while it is built)
  and published by renaming it onto its name. Windows renames no folder with
  a file open in it, so its builder holds it once it is in place; from before
  the rename until then a locked `.publishing-<process>-<n>` file beside it
  keeps the trim and the prune off it. When another process published
  the same composition first, theirs is kept; a root of another composition
  that no battle holds is set aside and removed; one that a battle holds is
  left as it is and the new composition is published beside it
  (`<map>-<process>-<n>`) until the battle ends. The trim and the prune leave
  a work folder or a folder being removed alone while it is locked or less
  than a minute old. Roots composed only to be measured (what
  a mod or a server's mods do to the play of each battle) are composed apart,
  in `mods/.overlay-measure/<process>-<n>/` (`MeasureOverlays`), one map at a
  time, and removed when the measure ends, so measuring never evicts a
  battle's root.
- With no mod installed, every mod off or "Classic only" on, nothing in
  `mods/.overlay/` is read and the unmodded library is returned directly.
- Every composed root and every mod's own root carries `.mod-changes.json`,
  the record of what the enabled mods changed, which Enhanced reads to step
  aside (below). The library has none.

### Mission setup in multiplayer

The server keeps a custom era in its rotation query even if it shares a
starting side with another era. Some add-ons use `ScriptCB_InMultiplayer`
to skip a local helper. When the network load omits chunks, the engine
replays the prepared chunks in a separate local VM. The local trace must
match the entire recorded chain. The network trace must start at the same
entry and preserve the order of the chunks it uses. Additional or reordered
network chunks fail admission.

Conquest budgets both the placed objects and the largest network update
before assigning roster slots. A common ceiling applies to the two main
armies. Smaller teams keep their authored counts. Admission checks the
constructed world again. Changing the bot preference does not change
this limit.

### Testing an installed mod in battle

Use a dedicated test profile. Install, prepare and enable the mod and its
dependencies in that profile. Check the preparation report for skipped
missions, missing assets and any options that require a separate selection.
Pick a playable ground mission. For the online check, choose one advertised
for multiplayer. An add-on can supply a different era or script for that mode.

Run the following from the repository root with the paths and identifiers for
your profile. This example uses the Unofficial 1.3 Patch on Mos Eisley.

```sh
export BFE_CONTENT_DIR="/path/to/prepared-library"
export BFE_USER_DATA_DIR="/path/to/test-profile"
export BFE_MODS_IDS="swbf2-unofficial-v13-patch"
export BFE_MODS_ENTRY="swbf2/tat2:gcw:con"
cargo test --manifest-path rust/Cargo.toml --locked -p bfe-client --test mods_singleplayer -- --ignored --nocapture
cargo test --manifest-path rust/Cargo.toml --locked -p bfe-client --lib a_modded_mission_is_joined_and_played -- --ignored --nocapture
```

The library path contains the 2004 content at its root and the 2005 content
under `swbf2/.content`. The profile contains `mods/state.json`. For stacked
mods, list the IDs in load order, separated by commas. A 2004 mission uses a
side instead of an era, for example `swbf1/nab2:rep:conquest`.

Both tests reject a fallback to the unmodified library. The local check spawns
a player, advances the simulation and measures movement. The online check
starts a dedicated server on loopback, verifies the advertised mods and
mission, then checks that the server acknowledges input and moves the player.
These are headless checks. Verify rendering, audio and performance over a
real network separately.

## Enhanced with a mod on

The rule: where an enabled mod replaces something an Enhanced look replaces or
tunes, Enhanced steps aside and the mod's own plays. Enhanced processing (how
the frame and the sound are made from whatever content the battle has) keeps
working on the mod's content. Classic is not changed by any of this. With every
mod off, or "Classic only" on, there is no record, so every Enhanced look is
exactly as it is without mods.

### The record of what the mods changed

`.mod-changes.json` (`rust/content/src/mods_changes.rs`) is written at the
family root of each composed root and each mod's own root. Paths and names are
lower case, relative to the family root:

- `files`: every file the mods wrote over the library. Sound is left out: it
  has its own rule (above, and the Enhanced sound below).
- `keys`: for a JSON file, the top-level keys it changed, and the second-level
  ones (`maps/<map>/map.json`: `sky`, `water`, `weather` with `precipitation`,
  `lighting`; an effects file: its effects and textures by name).
- `classes`: per `<section>/<class>` (`ordc/...`, `wpnc/...`, `entc/...`,
  `expc/...`), the names of the properties the mod changed, compared property
  by property with every version of the class the library has (in the same
  file, or in any army or map that has it), and passed down to each class made
  from it (`base`, and theirs, in any army's or map's file as the library or
  the mods have it). A class the library does not have is `*`: everything
  about it is the mod's.

A composed root's record is measured once against the library, over every
file the mods wrote into it, so a file a mod's root carries as the library
has it is no change.

The client checks the class properties, pictures and effect definitions each
look uses. In 2005 battles it checks the selected mission's effects file and
the picture that won the side, common, map and effects lookup. A new mission
owns only its own entries. An unreadable comparison stays local to its file.
A changed image also counts for the effects that draw it, including nested
emitters. Bolts use the shared `lightglow` and blades use the selected
`lightsabreglow` alongside their own pictures.
A battle writes one line to its log for each look it left to the mod
("Enhanced leaves the mod's own ...").

### Every Enhanced feature

Kinds: a **replacement** draws something of its own in place of the game's; a
**tuned value** changes a number the game's own look uses; **processing** makes
the frame or the sound better from whatever content the battle has.

| Enhanced feature (setting) | Kind | What it touches | With a mod on |
|---|---|---|---|
| Bolts and beams, sniper rail (`boltEffects`, `sniperEffects`) | replacement | the glow, core and light drawn for each bolt or beam class | a class whose `LaserTexture`, `LaserGlowColor`, `LightColor`, `LaserWidth`, `LaserLength`, `GlowLength`, `BlurLength`, `FadeOutTime`, `LightRadius` or `base` the mod changed, or whose bolt picture it changed, draws as the game does |
| 2005 rockets, missiles, torpedoes and bombs (`rocketEffects`) | replacement | the extra trail and blast made from the class's own effects | left out for a class whose `TrailEffect` or `Effect` the mod changed, or whose named effect it changed |
| Explosion size for hulls and vehicles (`destructionEffects`) | tuned value | the flash and shake sized from the class's damage reach | left out for an explosion class whose `Effect` the mod changed, or whose effect it changed |
| Droid deaths (`destructionEffects`) | replacement | the pieces thrown from the droid's own model | a droid class whose `ExplosionName`, `NumChunks`, chunk properties or `base` the mod changed, or whose explosion it changed, dies as the mod has it |
| 2005 craft exhaust (`exhaustEffects`) | replacement | the thrust glow and contrails | a craft class whose thrust or contrail properties or effects the mod changed keeps the mod's |
| Jetpacks (`jetpackEffects`) | replacement | the flame volume | a class whose `JetEffect` or `base` the mod changed, or whose jet effect it changed, keeps the mod's |
| Droideka shields (`droidekaEffects`) | replacement | the shell and aura | a shield weapon whose `ShieldEffect` or `base`, the effect or its picture the mod changed keeps the mod's |
| Arc casters (`arcCasterEffects`) | replacement | the arcs | an arc effect the mod changed, or whose picture it changed, keeps the mod's |
| Lightsabres (`saberEffects`) | tuned value | the glow tint and the trail's length | a blade whose `LightSaberTexture`, `LightSaberTrailColor`, `LightSaberLength`, `LightSaberWidth` or `base`, or whose picture, the mod changed keeps the game's glow and trail |
| Rain (`rainEffects`) | replacement | the rain sheets | a map whose `weather` precipitation the mod changed has the mod's rain |
| Ocean and shore (`oceanEffects`) | replacement | the sea surface and shore foam | a map whose `water` the mod changed draws the game's sea and shore (water quality still applies) |
| Storm sky over a stormy sea | replacement | the sky of a sea map with rain | a map whose `sky` the mod changed keeps the mod's sky |
| Sky seam join (`oceanEffects`) | tuned value | a seamed sky dome's picture, mirrored where it wraps | a map whose `sky` the mod changed keeps its dome's own seams |
| Sun disc aim (`oceanEffects`) | tuned value | the sun's disc, set where the outdoor light comes from | a map whose sun the mod changed (its entry in `common/sky/suns.json`) keeps the disc where its flare settings put it |
| 2004 sky flyers (`oceanEffects`) | tuned value | the Enhanced flights of the craft in the sky | a map whose sky folder (`maps/<map>/sky/`) the mod changed keeps the game's flights |
| Terrain shade (`terrainDetail`) | tuned value | far ground layers softened into their own colour 60 to 220 m out, and slope light on ground baked flat | a map whose painted ground (`maps/<map>/terrain_weights.bin` or a numbered `terrain_weights_<n>.bin`) the mod changed keeps its layers sharp and its baked light |
| Steam vents and fountains (`environmentEffects`) | replacement | the steam volumes and fountains | an effect the mod changed plays as the mod has it |
| 2005 reticles (`reticleEffects`) | replacement | outlines traced from the library's reticle pictures | a picture the mod changed is drawn as the mod has it |
| Bloom (`bloom`, 2005 Light Bloom) | post effect | the glow around bright parts of the frame | steps aside when the battle's mod brings its own bloom (the one switch: `Scene::set_mod_post`) |
| Enhanced sound (`audioQuality`) | processing, measured first | the sample rate and band of each sample and stream | the mod's sound plays as supplied unless the player opts into upscaling during preparation (below) |
| 2004 reticles (`reticleEffects`) | processing | outlines traced from the pictures the battle's HUD loaded | traced from the mod's pictures when it replaces them |
| Tree detail (`treeDetail`) | processing | canopies made from the map's own trees | made from the mod's trees |
| Texture compression (`textureCompression`) | processing | compressed copies of the pictures | a picture the mod replaced never uses the library's copy |
| Water quality, far terrain, bump mapping, lamp lighting, shadows, antialiasing, render scale and upscaler, soft particles, vehicle motion blur, death camera, spawn count motion | processing | how the frame is drawn | kept |
| Enhanced spatial sound, room acoustics, dynamics | processing | how the sound is mixed | kept |
| Droideka dust tint | tuned value | the dust colour under a droideka, per planet | kept: the game has no dust colour of its own for a mod to set |

Colour grading and vignette follow the active look. Soft focus uses the
map's own effects file. The wgpu ambient occlusion control can override
the active look as described above.

### Enhanced sound of a mod's sound

The desktop option `enhanceModAudio` defaults to off. Change it before
installing or preparing a Battlefront II mod again. The option requires a
library with Enhanced sound. A resumed preparation discards stale enhancements
when disabled. If the optional encoder fails, the receipt records a warning
and the mod keeps its original sound.

The preparation step `sound:enhanced` (`tools/zero_mod_sound.py`) makes the
Enhanced version of a mod's own sound as the library's sound has one: for each
bank whose sound the mod changed, and each library bank that plays a stream the
mod replaced, it runs the library's Enhanced chain (`tools/enhance_audio.py`)
on the mod's items. An item whose bytes the library has is not made again: its
record and file come from the library. Each of the mod's own items is measured
first (the band edge is where its level stays 60 dB below its loudest point
between 100 Hz and 4 kHz):

- at 40 kHz or more, with content up to 17.55 kHz (nine tenths of the chain's
  19.5 kHz): already as good as the chain would make it, so it has no Enhanced
  file and plays as made;
- at 40 kHz or more with a narrower band (from 7 kHz up): extended from its
  own band;
- under 40 kHz: the chain as for the game's own sound.

Only `audio/enhanced/<bank>/` is kept, less the files the library has byte for
byte. A mod prepared before this step has no Enhanced sound of its own until
it is prepared again.

### Configurable mod options

Mods for either game may ship an optional `bfe-mod-options.json` manifest in
`source/` (at the top or inside a wrapped mod folder). For 2005 mods only,
`rust/bfe-desktop/src/mods/options.rs` also detects standard option layouts
automatically: sound-bank and voice-over toggles when the mod ships its own
backup pairs (`sound/common_og.bnk`, `sound/{gal,global,myg}_ogvo.lvl`, or
`*_remvo.lvl`), a companion configurator alongside those archives, or the
full sound pack (`common.bnk` and `gal`, `global`, `hot`, `myg`, `pol` and
`tat` level files), alternate HUD aspect archives (`hud_16x09.lvl`, `hud_16x10.lvl`,
`hud_04x03.lvl`), Shader Patch preset data (`shader patch.yml`, `*.spfx` or
`shaderpatch/` anywhere in the mod's tree), toggleable `user_script_9.lvl`,
skin flags discovered statically from `side/skinchanger/*.txt` marker files and
`ScriptCB_IsFileExist` / `SetClassProperty` branches inside `user_script_9.lvl`
(unknown flags default to `server-choice` unless their branch modifies only
visual properties), and battle settings whose tags and defaults are read
directly from `load_save` inside `scripts/interface_controller.lvl` or
`scripts/ingame_controller.lvl`. Saved choices for groups or values that a
newer release removes are ignored cleanly. Idle backup files (`common_*.bnk`,
`*_ogvo.lvl`, `*_remvo.lvl`, `*-disable.lvl`) are kept out of the default
replacement map so they never overwrite active mod files during preparation.

During `prepare.py --mod`, `tools/zero_mod_options.py` prepares non-default HUD
and audio combinations into `prepared/<generation>/<family>/.options/` and
writes `.prepare-mod-options.json` with exact `preparedOverlay`,
`omitPrepared`, `restoreStockBanks` and `conditionalOverlays` deltas.
**Battle voice-over** keeps the saved key `clone-voice-over`. Its voice
streams change independently of music and map ambience. Reverting an item
exposes the previous active layer or the library. Enhanced samples follow
the chosen bank and Enhanced streams follow their own Classic pair. The
prepared `librarySegments` list identifies unchanged recordings by comparing
the encoded bytes, channel layout, frames and rate. Only those lines in a
replaced stream can reuse library translations or omitted Enhanced files.

In `compose_root_held` (`rust/content/src/mods_overlay.rs`), each layer resolves its
active options into the overlay cache key (with a digest of what they do, as
the record defines them, the prepared folder played and the layer's Enhanced
sound as it is now, none of which its prepared hash covers), omits reverted
prepared files, restores reverted sound banks, layers any matching
`preparedOverlay` or `conditionalOverlays`
(whose sound banks and streams count as the layer's own when each bank's
Enhanced sound is picked), writes active script flag files and emits
`mod-options.json` at the composed family root: each mod's choices under
`mods` (a mod with class rules is listed with or without options, and one composed as the
server's carries `serverScope`) and the mods' load order under `order` (a reader taking one value from
several mods takes the last, `composed_options`). A flag file is there when
any mod's choice puts it there; a choice that clears one clears only what its
own mod, or the library, put there. Each option group carries a
scope (`player-choice` or `server-choice`): in online sessions
(`session_battle_root`), `player-choice` options keep the player's own choice
while `server-choice` options stay at the server's default so gameplay
fingerprints and simulation admission digests never diverge.

### What a mod's user scripts set on classes

A mod's `user_script_N.lvl` runs in every mission the game plays and sets class properties by
the flag files its options place (`side/skinchanger/*.txt`): the soldier skins, legions by map,
hero costumes and craft models of a skin changer. Preparation never runs the mod's code: the
`skins` step of `tools/zero_mod2.py` (`tools/zero_mod_skins.py`) has the script recorder
(`bfe-script-tool userscripts`, `rust/bfe-script/src/recorder/user_scripts.rs`) replay each
mission with those scripts where the game's patched interface runs them, once for the default
flag files, once for each other choice, once for each set of choices of groups that change the
same classes, and once with the mission alone (its own settings are not the scripts'). The step
writes `skins/<mod id>/rules.json` (per mission script: what the defaults set and what each
choice changes) and, in `actors/` and `textures/` beside it, every body and picture a look
names. The writer resolves each replay in its own archive order, including the named packages
and add-on sides it reads. Look rules use the side and class together. An optional fifth
field identifies the exact body or sheet, so two choices can use different assets with the
same authored name. A successful combination that restores the defaults keeps an empty
set. The client and server then skip the individual changes for that combination.

File queries during setup use the active game tree. The option flags belong to the
selected configuration. Each prepared mission keeps its positive setup probes so the
simulation can repeat those answers without reading the installation.

When a mission calls a user script's `ChangeSkin(name)` helper in `ScriptInit`,
the recorder lets the helper see soldier classes already requested from side
archives, even before the mission adds them to teams. It saves the ordered
requests in `skinRequests` alongside the resulting class rules. Nested helper
calls and later option overrides contribute to those rules without adding
mission requests. The local scene and joined clients use the recorded looks
when the live setup makes the same requests in order. Disabling the helper
script restores the looks from the remaining scripts. This handles setup
only. A callback cannot change a soldier's appearance during play.

Each rule says what Battlefront Eternal does with it. A look (`GeometryName`,
`OverrideTexture`, `OverrideTexture2`, `SkeletonRootScale` of a soldier class) is drawn by the
client only (`rust/bfe-content-native/src/looks.rs`): the class keeps its prepared body, gun
tips and clearance in the battle, so the fingerprint and the digests never change. A look's
`SkeletonRootScale` replaces the one the class was prepared with; a scale must be a finite
positive number, and any other value is ignored. A class play rule such as `CollisionRootScale` is
taken by the battle's admission on the server and every client alike
(`rust/content/src/mod_rules.rs`), and the battle prints each one it applies. Play is composed
apart from looks: only the mods a server shares (`serverScope` in `mod-options.json`), with
their server choices as chosen and every player choice at its default, so a player's own choice
never removes or blocks a play rule; an unsupported change or another skeleton steps aside the
look only. Both compositions read the mods in `order` (the server's last), so the later mod wins a class and a player's own
cosmetic layer never beats the server's mod. The 2005 fingerprint names changes to loaded classes under
`mod-play/<class>/<property>`. The server also shares the mission-level
`mod-play/@mission/aivehiclenotifyradius` entry when a user script sets
`SetAIVehicleNotifyRadius` in `ScriptPostLoad`. The last active assignment
takes precedence over the mission's initial value. Disabling that script
restores the value from the remaining scripts or the mission itself. A
mod with looks only plays the same battle. The admission's record of the files it read leaves
the options file and the rules out, so a battle without mods, or with looks only, admits as
before. A soldier's accessory can be replaced or cleared independently of its body.
The body supplies a channel byte per part in its `.skin` file. Only channels 1 and 2
take overrides. Zero keeps the material fixed. A corrupt file leaves all materials fixed.
Only older sides missing both the channel file and `actors/skin.version` use sheet ranking.
A first-person arm change uses an already prepared rig with the requested archive,
model and animation bank. The original binding stays in place if the rig is missing
or incompatible. Low detail models are skipped. A class with an unsupported change, a skeleton other than its own, or animations that do not bind on
the look's body keeps everything as prepared, and the client says so.

The `skins` step reads every mission the mod lists, campaign ones included, sizes the sets of
choices before it replays them (with caps on sets per group, in all, and on the recorder's runs,
output and calls), and never counts a replay that failed as a change: a mission whose base or
mission-alone replay failed is left out. A choice that takes a user script out is replayed with
the others and takes away, after every other choice, only what that script set. A body or picture path that would leave the mod's
folder is refused on both sides. What the step could not read is listed in `problems` in
`rules.json` and shown with the preparation's problems: missions left out, a failed replay, a
user script without flag options, and the calls the recorder does not model. A choice that
changes nothing shown, and a group left with no such choice, are listed in
`.prepare-mod-options.json` (`hiddenChoices`, `hidden`) and left off the MODS screen.

## The catalogue and downloads

The featured mods come from a catalogue served at
`https://battlefronteternal.com/mods/catalog.json` (JSON, snake_case keys), so
it can change without a release; the client caches the last copy under
`mods/cache/catalogue.json` and falls back to it, or to the bundled copy built
into the client, when it is offline. Per mod it gives the id, game, name,
version, authors, kinds, page address, download addresses, SHA-256 and size of
the archive, licence or permission note, picture address, description, what it
adds, the build it was tested with and the result (`works`,
`works-with-gaps`, `not-yet`) with its gaps, and optionally the MD5 its host
lists, the archive's format and the ids of the mods it `requires`.

- An entry installs in one click only when it has at least one `https://`
  download address with no credentials in it and a SHA-256. Every address,
  and every address a redirect leads to, must be `https://`.
- A download streams into a temporary file under `mods/`, is checked against
  its SHA-256 and size cap as it arrives, and is installed from there; a
  mismatch, a failure or a cancel removes it and installs nothing. Installing
  the same catalogue entry again updates the mod in place.
- The Downloads watch knows a file first by what it says of itself, from a
  few small reads (nothing is run or unpacked): a part's description after
  its archive (title, archive name, release), an installer's product name,
  the file names in an archive's directory. An entry's `identify` block lists
  what to look for: `titles` and `products` (every word of one item, in any
  order), `archives` (a part's archive name) and `file_names` (patterns with
  `*` and `?`, at least three other characters, matched against the
  download's name or a name inside it). Else it is known by one of the
  `file_names` listed for the entry or its parts, or by a pattern; a program
  or a `.bin` known only by a pattern must also read as an installer or a
  part. Size is only a hint: it never turns down a name or content match,
  and alone it matches only an entry with no names and no `identify`.
- An installed catalogue mod is offered an update by a download of its entry
  that says another release than the record's `package_version` (or says one
  when the record has none) and arrived after the install (`installed_at`;
  when that is not known, it is offered), or that says none (a ZIP whose
  parts cannot be read cheaply), is not a file the mod was installed from and
  arrived after the install. With several, the latest to arrive is offered.
  The update installs under the same id through the same replace, so
  `mods/state.json` (on or off, load order, options) is not touched.
- The client runs on the newest of the catalogues it has: a fetched or cached
  catalogue whose `updated_at` (ISO 8601, compared year to second; a missing
  or unreadable date counts as the oldest) is earlier than the bundled one's
  gives way to the bundled one. The cache always keeps the bytes as served,
  so another client version sharing the folder reads it as published.
- Catalogue levels: a client has a level (`CATALOGUE_LEVEL`: 1 for every
  client before the December 2026 preview, 2 for installer and multipart
  support, 3 for v1.3 custom eras and modes on existing maps). An entry's optional
  `supported_from_level` (a whole number) is the lowest level that installs
  and plays it: at or above it the entry reads as `"support": "now"`, below
  it as `"later"` with the note "the latest Battlefront Eternal update". The
  entry itself keeps `"support": "later"` and that note for clients from
  before levels, which ignore the field. A level that is not a whole number
  from 0 up is ignored. Raise `CATALOGUE_LEVEL` when a client learns to
  install a kind of mod an older one cannot, and give that mod's entry the
  new level.
- The catalogue's response is capped at 4 MB, a picture at 8 MB and 4,096
  pixels a side, an archive at its listed size (8 GB when none is listed).
- Card pictures are cached under `mods/cache/images/` as PNG or JPEG; a WebP
  picture is decoded with `image-webp` (safe Rust) and kept as PNG.
- A mod's record keeps the catalogue's `requires`.

## Online

A server without mods, and a player without mods, behave exactly as before:
no reply gains a field, and the protocol is unchanged (5).

- A server's mods live in `modsDir` (in `config.json`; `<data>/mods` when it
  is absent), laid out as a player's. A rotation entry on a map an enabled,
  prepared mod there adds is played from that mod's prepared root; enabled
  replacement mods in `modsDir` are layered onto the server's battles in load
  order and declared in the server's `mods` list.
- Its `/info` reply, its directory entry and its LAN reply list the mods its
  rotation plays (`mods`: id, name, version, authors, `contentHash`,
  `sizeBytes`, `sourceUrl` and the `maps` it adds; a LAN reply keeps the id,
  name, version, hash and size, as it is one datagram). `contentHash` is the
  SHA-256 of the archive the mod was installed from, else of its prepared
  files. A mod's map is listed under the title its mod gives it.
- `"allowClientMods": false` in `config.json` forbids players' own mods on
  the server; the replies then say `"allowClientMods": false`.
- A player who joins plays a battle from their own copy of the server's mods
  (maps and server replacement mods) when their hashes match, whether they
  have them switched on or not. When the server allows client mods, the
  player's own enabled cosmetic-only replacement mods (`audio/`,
  `common/shell/`, `common/hud/`) may also overlay; simulation-affecting mods
  the server does not play are never read in the session.
- A player without the mod, or with another version of it, sits that battle
  out in the spectator seats, as for any map they have not prepared; the line
  on the screen names the mod ("SITTING OUT: needs mod Coruscant: City.
  Joining next."), and they join the next battle by themselves.
- A player whose copy has the server's hash but whose prepared files differ is
  refused with the mod's name, version and authors.
- `ModContext::effective_session_mods` gives the manager what a server needs:
  its mods the player lacks (with the catalogue's entry and whether it pins
  the very archive the server declared), their size, the player's own mods off
  for the session (all of them where the server forbids client mods, else
  every one but the cosmetic ones), and the roots the session plays from.
