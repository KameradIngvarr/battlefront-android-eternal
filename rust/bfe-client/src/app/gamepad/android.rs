//! Android supplies normalized controls. Bindings, tuning and commands are shared with desktop.
use super::{direction, menu_key_for, settings, step_open_list, take_menu_release, Face, Key};
use crate::{
    app::{battle::BattleController, settings::AppSettingsStore, shell::{ShellHost, ShellTransition}, slint_ui::SlintHost},
    audio::SharedAudioRouter,
    input::controller::{binding, Binding},
};
use bfe_battle_ui::scoreboard::ScoreboardPad;
use bfe_family::GameFamily;
use bfe_interface::{
    hotkeys::ControlContext,
    option_pages::{PadEvent, PAD_BUTTONS_PAGE, PAD_SETTINGS_PAGE},
};
use bfe_shell::screens::{ia_setup::IaControl, ScreenId, ShellApp};
use std::{path::PathBuf, time::{Duration, Instant}};

#[derive(Default)]
pub struct AndroidPad {
    device: Option<(Face, String)>,
    axes: [f32; 4],
    navigation: Option<(Key, Instant)>,
    list_cursor: Option<i32>,
    menu_held: Vec<(Key, &'static str)>,
    scoreboard: Option<(Key, Key, Instant, bool)>,
    profile: settings::Profile,
    directory: PathBuf,
    player_name: String,
    rebind: Option<(GameFamily, ControlContext, usize)>,
    captions: Option<(GameFamily, [&'static str; 3])>,
}

impl AndroidPad {
    pub fn attach(&mut self, vendor: Option<u16>, name: String) {
        self.device = Some((Face::of(vendor, &name), name));
        self.captions = None;
    }

    pub fn detach(&mut self, battle: Option<&mut BattleController>, settings: &mut AppSettingsStore) {
        if self.device.is_none() { return }
        if let Some(battle) = battle {
            for (_, code) in self.menu_held.drain(..) {
                battle.handle_key(code, false, false, settings);
            }
            if self.scoreboard.is_some_and(|(_, _, _, shown)| shown) {
                battle.handle_key("Tab", false, false, settings);
            }
            battle.input.release_controller();
            battle.restore_control_captions(settings);
        }
        self.menu_held.clear();
        self.scoreboard = None;
        self.device = None;
        self.axes = [0.; 4];
        self.navigation = None;
        self.list_cursor = None;
        self.captions = None;
    }

    pub fn axes(&mut self, axes: [f32; 4]) {
        if self.device.is_some() {
            self.axes = axes.map(|axis| if axis.is_finite() { axis.clamp(-1., 1.) } else { 0. });
        }
    }

    pub fn sync_options(&mut self, settings_store: &AppSettingsStore, shell: Option<&mut ShellHost>) {
        let name = &settings_store.player.profile_name;
        if self.directory.as_os_str().is_empty() || self.player_name != *name {
            self.player_name.clone_from(name);
            self.directory = settings::directory(&settings_store.paths.user_data, name);
            self.profile = settings::Profile::load(&self.directory);
            self.captions = None;
        }
        let Some(shell) = shell else { return };
        let ctrl = &mut shell.options_ctrl;
        let shown = ctrl.stack.screens.iter().any(|s| s.id == PAD_SETTINGS_PAGE || s.id == PAD_BUTTONS_PAGE);
        if !shown && ctrl.pad.events.is_empty() {
            self.rebind = None;
            return;
        }
        for event in std::mem::take(&mut ctrl.pad.events) {
            if let PadEvent::Rebind { family, tab, row } = &event {
                self.rebind = ControlContext::from_tab(tab).map(|seat| (*family, seat, *row));
            } else if let Err(error) = settings::apply(&mut self.profile, &event, &self.directory) {
                eprintln!("{error}");
            } else {
                self.captions = None;
            }
        }
        if !ctrl.pad_capturing() {
            self.rebind = None;
        }
        let (face, name) = self.device.as_ref().map_or((None, ""), |(face, name)| (Some(*face), name.as_str()));
        let mut page = settings::page(&self.profile, ctrl.pad.family, &ctrl.pad.tab, face, name, None);
        page.rows.retain(|row| row.id != "pad.vibration");
        if page != ctrl.pad.page {
            ctrl.pad.page = page;
            ctrl.refresh_pad_screen();
        }
    }

    fn capture(&mut self, key: Key, down: bool, shell: Option<&mut ShellHost>) -> bool {
        let Some((family, seat, row)) = self.rebind else { return false };
        if down {
            self.rebind = None;
            if key != Key::Start {
                if let Err(error) = settings::rebind(&mut self.profile, family, seat, row, key, &self.directory) {
                    eprintln!("{error}");
                }
                self.captions = None;
            }
            if let Some(shell) = shell {
                shell.options_ctrl.end_pad_capture();
            }
        }
        true
    }

    pub fn shell_button(&mut self, key: Key, down: bool, shell: &mut ShellHost, ui: Option<&mut SlintHost>, settings: &mut AppSettingsStore, audio: &SharedAudioRouter) -> Option<ShellTransition> {
        if self.capture(key, down, Some(shell)) || !down {
            return None;
        }
        let key = menu_key_for(key, self.profile.tuning.swap_confirm);
        if let Some(ui) = ui {
            let open = ui.picker_list_open() || ui.browser_list_open();
            if !open {
                self.list_cursor = None;
            }
            let step_game = matches!(key, Key::Lb | Key::Rb)
                && ui.root.get_active_screen() == "ia" && shell.app.popup.is_none();
            if open || step_game {
                match key {
                    Key::Up | Key::Left | Key::Lb => step_open_list(ui, -1, &mut self.list_cursor),
                    Key::Down | Key::Right | Key::Rb => step_open_list(ui, 1, &mut self.list_cursor),
                    Key::South | Key::Start | Key::East | Key::Back => {
                        ui.close_picker_lists();
                        ui.close_browser_lists();
                    }
                    _ => {}
                }
                return ui.drain_actions(shell, settings, audio);
            }
        }
        if shell.app.current_screen() == ScreenId::InstantAction
            && shell.app.popup.is_none() && shell.app.ia_setup.page.is_none()
        {
            match key {
                Key::Left => {
                    step_instant_choice(&mut shell.app, true);
                    return None;
                }
                Key::Right => {
                    step_instant_choice(&mut shell.app, false);
                    return None;
                }
                _ => {}
            }
        }
        let code = key.menu()?;
        shell.handle_key_with_shift(code, key == Key::Lb, settings, audio)
    }

    pub fn battle_button(&mut self, key: Key, down: bool, battle: &mut BattleController, gameplay: bool, mut shell: Option<&mut ShellHost>, settings: &mut AppSettingsStore) {
        if let Some(code) = take_menu_release(&mut self.menu_held, key, down) {
            battle.handle_key(code, false, false, settings);
            return;
        }
        if self.capture(key, down, shell.as_deref_mut()) {
            return;
        }
        let menu = menu_key_for(key, self.profile.tuning.swap_confirm);
        if let Some((held, logical, _, shown)) = self.scoreboard {
            if held == key {
                if !down {
                    self.scoreboard = None;
                    if shown {
                        battle.handle_key("Tab", false, false, settings);
                    } else if gameplay {
                        battle.input.pad_button(logical, true);
                        battle.input.pad_button(logical, false);
                    }
                }
                return;
            }
        }

        if battle.options_open {
            if let (true, Some(shell), Some(code)) = (down, shell, menu.menu()) {
                shell.options_ctrl.on_key_down(code, menu == Key::Lb);
                shell.flush_options_controller(settings);
            }
            return;
        }
        if gameplay && key != Key::Start {
            let (game, seat) = self.occupy(battle);
            let logical = self.profile.logical(game, seat, key);
            if down && binding(game, seat, logical) == Binding::MapScoreboard {
                self.scoreboard = Some((key, logical, Instant::now(), false));
            } else {
                battle.input.pad_button(logical, down);
            }
            return;
        }
        if !down {
            return;
        }
        let face = match menu {
            Key::South => Some(ScoreboardPad::Confirm),
            Key::East => Some(ScoreboardPad::Back),
            Key::North => Some(ScoreboardPad::Details),
            _ => None,
        };
        if face.is_some_and(|face| battle.end_board_pad(face)) {
            return;
        }
        let code = match (menu, battle.overlay_route().pad_on_spawn_page()) {
            (Key::Start, _) => Some("Escape"),
            (Key::South, true) => Some("Space"),
            (Key::Rb, true) => Some("Tab"),
            (Key::Lb, true) => Some("TabBack"),
            _ => menu.menu(),
        };
        if let Some(code) = code {
            self.menu_held.push((key, code));
            battle.handle_key(code, true, false, settings);
        }
    }

    pub fn battle_frame(&mut self, battle: &mut BattleController, gameplay: bool, settings_store: &mut AppSettingsStore) {
        if gameplay {
            if let Some((face, _)) = self.device {
                let (game, _) = self.occupy(battle);
                use ControlContext::{Infantry, Starfighter};
                let captions = [(Starfighter, Key::South), (Infantry, Key::Left), (Infantry, Key::Right)]
                    .map(|(seat, key)| self.profile.caption(game, seat, key, face));
                if self.captions != Some((game, captions)) {
                    let hints = if game == GameFamily::Swbf2 { settings::hint_texts(&self.profile, face) } else { Vec::new() };
                    battle.set_pad_captions(captions, hints);
                    self.captions = Some((game, captions));
                }
            }
            if let Some((key, logical, since, false)) = self.scoreboard {
                if since.elapsed() >= Duration::from_millis(300) {
                    battle.handle_key("Tab", true, false, settings_store);
                    self.scoreboard = Some((key, logical, since, true));
                }
            }
        } else if battle.input.controller.seat.is_some() {
            battle.input.release_controller();
        }
    }

    fn occupy(&self, battle: &mut BattleController) -> (GameFamily, ControlContext) {
        let next = (battle.authority.family(), battle.controller_context());
        if battle.input.controller.seat != Some(next) {
            battle.input.release_controller();
            battle.input.controller.occupy(next.0, next.1);
        }
        battle.input.controller.axes = self.axes;
        battle.input.controller.tuning = self.profile.tuning;
        battle.input.controller.rate_turret = battle.rate_turret();
        next
    }

    pub fn navigation(&mut self, now: Instant, gameplay: bool) -> Option<Key> {
        let key = if gameplay || self.device.is_none() || self.rebind.is_some() {
            None
        } else {
            direction(self.axes[0], self.axes[1])
        };
        let Some(key) = key else {
            self.navigation = None;
            return None;
        };
        let same = self.navigation.filter(|(previous, _)| *previous == key);
        if same.is_some_and(|(_, next)| now < next) {
            return None;
        }
        let delay = if same.is_some() { 140 } else { 400 };
        self.navigation = Some((key, now + Duration::from_millis(delay)));
        Some(key)
    }

    pub fn keyboard_navigation(ui: Option<&mut SlintHost>, down: bool) {
        if let Some(ui) = ui.filter(|_| down) {
            ui.set_keyboard_nav(true);
        }
    }
}

// The D-pad cycles the map, mode and era without requiring a pointer.
fn step_instant_choice(app: &mut ShellApp, mode: bool) {
    let maps = app.ia_maps();
    let picker = &app.ia_setup.picker;
    let choices: Vec<_> = if mode {
        picker.modes(&maps).into_iter().enumerate()
            .filter(|(_, option)| !option.playable.is_empty())
            .map(|(index, option)| (IaControl::Mode(index), picker.mode_ticked(&maps, &option.code)))
            .collect()
    } else {
        picker.eras(&maps).into_iter().enumerate()
            .filter(|(_, (_, _, playable))| *playable)
            .map(|(index, (code, _, _))| (IaControl::Era(index), picker.era_ticked(&maps, &code)))
            .collect()
    };
    if choices.is_empty() {
        return;
    }
    let next = choices.iter().position(|(_, on)| *on).map_or(0, |i| (i + 1) % choices.len());
    for (i, (control, ticked)) in choices.into_iter().enumerate() {
        if ticked != (i == next) {
            app.ia_control(control);
        }
    }
}
