//! Locator Heads for Sunrise (native .smod): the hooks that feed the
//! pure-logic engine in `engine.rs`.
//!
//! The engine keeps all state behind one mutex; the hooks do the game's I/O:
//! - `client_tick_pre` polls the tracked waypoints and the player list
//!   through `ClientSession` reads (`client_waypoints`, `client_tab_list`)
//!   and rebuilds the engine's mirror tables wholesale each tick, so a
//!   waypoint or a name that leaves is gone at once. It also watches the
//!   local player's experience total for XP gains, which is how the mod
//!   knows the XP bar is up (see `experience_recent` below).
//! - `gui_layer_post` for `minecraft:contextual_info_bar` paints the heads,
//!   borders, names and compass on top of the bar vanilla just drew, when
//!   the locator bar is the current contextual bar (see `locator_current`).
//!   Vanilla draws the background, the level number and the dots itself;
//!   the mod never cancels the layer, so the XP and jump bars are untouched.
//! - `register_client_commands` declares `/lh` and `/locatorheads` (with
//!   their subcommands) to the chat tree, each usage carrying an executor,
//!   so they colour and complete instead of showing red while typing.
//! - `register` declares the thirteen settings on the mod's page in
//!   Options > Mods, in Display, Compass, Border and Names clusters.
//!
//! The draw path (the open question for this mod, settled by reading the
//! new SDK): `gui_layer_post` lends a `DrawContext`, and
//! `GuiCanvas::player_face` draws a player's skin head (face, then hat)
//! by UUID, falling back to the default skin until the real one is
//! downloaded, so the call never waits. That is the exact head draw the
//! old mixin did by hand from the GUI atlas — now one call.
//!
//! The contextual-bar gate is reconstructed, because the API does not
//! expose which bar the HUD shows (`has_waypoints`' doc: "Which bar the
//! HUD shows is not exposed: vanilla's `Hud.nextContextualInfoState` is
//! private"). The locator bar is current exactly when the server tracks
//! waypoints, the player has not gained XP in the last 100 ticks (the
//! XP bar takes over for a few seconds after a gain), and no jumpable
//! mount is being charged. The 100-tick window is a best-effort
//! reconstruction of vanilla's few-seconds XP bar.
//!
//! Known gap vs the mixin version: the loaded-player merge is not
//! reproduced. `level_visit_online_players` is server-side only and
//! `EntityRef::uuid` takes `&mut dyn ServerHost`, so a client mod cannot
//! map a loaded entity to a player UUID. Heads come from server-tracked
//! waypoints only. On a vanilla server (which tracks player waypoints —
//! that is what makes the locator bar appear at all) every player gets a
//! head at any distance, as before. A nearby player on a server that
//! tracks non-player waypoints but not that player's waypoint gets no
//! head, and close players' heads sit on the waypoint's block centre
//! rather than their eye position.
//!
//! The thirteen registered settings hold the values the settings page
//! edits. The filter lists are free text, so they live in the
//! `locator_heads-config` file under the game's `config/` folder
//! (`key=value` lines), set with `/lh filter include/exclude`.
//! This is the first Sunrise build, so there is no previous .smod saved
//! state to migrate; state starts fresh (the .hnmod 1.0.0's state lives
//! in the Horizon/Starling game, unreachable).
//!
//! Chat lines the mod prints are branded in two colours — the tag amber
//! (#dc8d2c) and bold, the message body moon grey (#c3c6cf) — in the glue
//! `say()` helper only; the engine keeps returning plain lines.
//! The HUD itself is not chat, so the bar is never branded.

use mod_api::{
    self, ClientHost, ClientPlayerLoggingInEvent, ClientTickPreEvent, ClientWaypointTarget,
    Command, CommandArgument, CommandArgumentValue, CommandInvocation, DrawContext, GameMode, GuiCanvas,
    GuiLayerPostEvent, Hooks, Host, HudMode, RegisterClientCommandsEvent, Registrar,
    RegistrationContext, SettingChangedEvent, SettingKey, SettingSpec, SettingValue, TeamColor,
    Text,
};
use mod_api::text::TextStyle;
use std::collections::HashMap;
use std::ops::ControlFlow;
use std::sync::{LazyLock, Mutex};

mod engine;

/// The settings the mod's page edits; the filter lists live in the
/// `locator_heads-config` file, so the commands can still change them.
const REGISTERED_SETTINGS: [&str; 13] = [
    "enabled",
    "heads",
    "head_size",
    "compass",
    "compass_color",
    "compass_coords",
    "compass_shadow",
    "border",
    "border_style",
    "border_thickness",
    "names",
    "filter_mode",
    "static_border",
];

const CONFIG_FILE: &str = "locator_heads-config";

/// The XP bar's window after an XP gain, in ticks (vanilla's few
/// seconds): while it runs, the XP bar is the current bar, not the
/// locator bar, so no heads draw.
const XP_RECENT_TICKS: i32 = 100;

/// The owner-bound keys `register` returned for the thirteen settings.
#[derive(Clone, Copy)]
struct SettingKeys {
    enabled: SettingKey,
    heads: SettingKey,
    head_size: SettingKey,
    compass: SettingKey,
    compass_color: SettingKey,
    compass_coords: SettingKey,
    compass_shadow: SettingKey,
    border: SettingKey,
    border_style: SettingKey,
    border_thickness: SettingKey,
    names: SettingKey,
    filter_mode: SettingKey,
    static_border: SettingKey,
}

static SETTING_KEYS: LazyLock<Mutex<Option<SettingKeys>>> =
    LazyLock::new(|| Mutex::new(None));

/// The local player's last-seen experience total, and the GUI tick of
/// the last gain (`None` until the first read / after a login).
static XP_STATE: LazyLock<Mutex<(Option<i32>, Option<i32>)>> =
    LazyLock::new(|| Mutex::new((None, None)));

#[derive(Default)]
struct Mod;

/// One file as text, if it exists and is UTF-8.
fn read_file(host: &dyn ClientHost, name: &str) -> Option<String> {
    std::fs::read_to_string(host.config_dir().join(name)).ok()
}

/// Replace one file with `text`.
fn write_file(host: &dyn ClientHost, name: &str, text: &str) {
    let _ = std::fs::create_dir_all(host.config_dir());
    let _ = std::fs::write(host.config_dir().join(name), text);
}

/// `key=value` lines, one per line; the first `=` splits key from value.
fn parse_config(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            let key = key.trim();
            if key.is_empty() {
                return None;
            }
            Some((key.to_string(), value.to_string()))
        })
        .collect()
}

/// The registered setting key for a setting name, if `register` ran.
fn setting_key(name: &str) -> Option<SettingKey> {
    let keys = SETTING_KEYS.lock().unwrap_or_else(|e| e.into_inner());
    let keys = (*keys)?;
    Some(match name {
        "enabled" => keys.enabled,
        "heads" => keys.heads,
        "head_size" => keys.head_size,
        "compass" => keys.compass,
        "compass_color" => keys.compass_color,
        "compass_coords" => keys.compass_coords,
        "compass_shadow" => keys.compass_shadow,
        "border" => keys.border,
        "border_style" => keys.border_style,
        "border_thickness" => keys.border_thickness,
        "names" => keys.names,
        "filter_mode" => keys.filter_mode,
        "static_border" => keys.static_border,
        _ => return None,
    })
}

/// Read the settings and files into the engine. The registered settings
/// come from the host's typed reads, translated into the engine's stored
/// strings; the filter lists come from the config file.
fn load(host: &dyn ClientHost) {
    let config = read_file(host, CONFIG_FILE)
        .map(|text| parse_config(&text))
        .unwrap_or_default();
    engine::load(&|key| match key {
        "enabled" | "heads" | "compass" | "compass_coords" | "compass_shadow" | "border" => {
            setting_key(key)
                .and_then(|k| host.setting_bool(k).ok())
                .map(|b| b.to_string())
        }
        "head_size" => setting_key(key)
            .and_then(|k| host.setting_f64(k).ok())
            .map(|f| format!("{}", f as usize)),
        "compass_color" | "border_thickness" => setting_key(key)
            .and_then(|k| host.setting_choice(k).ok())
            .map(|c| c.to_string()),
        "border_style" => setting_key(key)
            .and_then(|k| host.setting_choice(k).ok())
            .map(|c| if c == 1 { "static".to_string() } else { "team".to_string() }),
        "names" => setting_key(key)
            .and_then(|k| host.setting_choice(k).ok())
            .map(|c| match c {
                1 => "always".to_string(),
                2 => "looking_at".to_string(),
                3 => "player_list".to_string(),
                _ => "off".to_string(),
            }),
        "filter_mode" => setting_key(key)
            .and_then(|k| host.setting_choice(k).ok())
            .map(|c| match c {
                1 => "include".to_string(),
                2 => "exclude".to_string(),
                _ => "all".to_string(),
            }),
        "static_border" => setting_key(key)
            .and_then(|k| host.setting(k).ok())
            .and_then(|v| match v {
                SettingValue::Color(rgb) => Some(format!("{rgb:06X}")),
                _ => None,
            }),
        "include" | "exclude" => config.get(key).cloned(),
        _ => config.get(key).cloned(),
    });
}

/// Write the engine's queued store writes: registered settings through
/// the host, the filter lists through the config file.
fn persist(host: &mut dyn ClientHost) {
    let store = engine::take_store();
    if store.is_empty() {
        return;
    }
    let mut config: HashMap<String, String> = read_file(host, CONFIG_FILE)
        .map(|text| parse_config(&text))
        .unwrap_or_default();
    let mut config_changed = false;
    for (key, value) in store {
        if key == "include" || key == "exclude" {
            config.insert(key, value);
            config_changed = true;
        } else if REGISTERED_SETTINGS.contains(&key.as_str()) {
            if let Some(k) = setting_key(&key) {
                let setting = match key.as_str() {
                    "head_size" => value
                        .parse::<f64>()
                        .map(SettingValue::Range)
                        .unwrap_or(SettingValue::Range(5.0)),
                    "compass_color" | "border_style" | "border_thickness" | "names"
                    | "filter_mode" => value
                        .parse::<usize>()
                        .map(SettingValue::Choice)
                        .unwrap_or(SettingValue::Choice(0)),
                    "static_border" => engine::parse_hex_color(&value)
                        .map(SettingValue::Color)
                        .unwrap_or(SettingValue::Color(0xFFFFFF)),
                    _ => SettingValue::Toggle(value == "true"),
                };
                let _ = host.set_setting(k, setting);
            }
        } else {
            config.insert(key, value);
            config_changed = true;
        }
    }
    if config_changed {
        let text = config
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("\n");
        write_file(host, CONFIG_FILE, &text);
    }
}

/// Send one branded chat line: the tag in amber (#dc8d2c), bold, and the
/// message body in moon grey (#c3c6cf), two spans in one line. Built in
/// the glue `say()` helper only; the engine keeps returning plain lines.
/// `TextStyle` is `#[non_exhaustive]`, so it is built from its default
/// and the fields set, not from a struct literal.
fn say(host: &mut dyn ClientHost, line: &str) {
    let mut tag_style = TextStyle::default();
    tag_style.color = Some("#dc8d2c".to_string());
    tag_style.bold = Some(true);
    let mut body_style = TextStyle::default();
    body_style.color = Some("#c3c6cf".to_string());
    let text = Text::literal("[Locator Heads] ")
        .with_style(tag_style)
        .append(Text::literal(line).with_style(body_style));
    let _ = host.chat_line(text);
}

/// Send the engine's answer: its chat lines, branded.
fn answer(host: &mut dyn ClientHost, lines: Vec<String>) {
    for line in lines {
        say(host, &line);
    }
}

/// Render one parsed argument back to the text the player typed: a
/// `String` (word/string/greedy text) arrives as typed, numbers as
/// decimal.
fn render_argument(value: &CommandArgumentValue) -> String {
    match value {
        CommandArgumentValue::String(text) => text.clone(),
        CommandArgumentValue::Integer(n) => n.to_string(),
        CommandArgumentValue::Long(n) => n.to_string(),
        CommandArgumentValue::Number(n) => {
            if n.fract() == 0.0 && n.is_finite() {
                format!("{}", *n as i64)
            } else {
                format!("{n}")
            }
        }
        CommandArgumentValue::Boolean(b) => b.to_string(),
        _ => String::new(),
    }
}

/// Rebuild the typed command line from a v3 invocation, WITH a leading
/// slash, exactly as the player typed it. The engine answers the line
/// WITHOUT the slash, so the executor strips it before calling in.
fn rebuild_command_line(literals: &[String], arguments: &[CommandArgument]) -> String {
    let mut line = format!("/{}", literals.join(" "));
    for argument in arguments {
        line.push(' ');
        line.push_str(&render_argument(&argument.value));
    }
    line
}

/// One registered usage's executor: rebuild the command line the engine
/// answers (`"/" + literals + rendered arguments`, exactly as the player
/// typed it) and run it like the old `command` hook did. Returns
/// `Some(0)` on success; `None` when the mod is off or the line is not
/// one of the mod's commands.
fn execute_command(host: &mut dyn ClientHost, invocation: &CommandInvocation) -> Option<i32> {
    if !host.on(engine::ID) {
        return None;
    }
    load(host);
    let line = rebuild_command_line(&invocation.literals, &invocation.arguments);
    let out = engine::command(&line[1..])?;
    answer(host, out.lines);
    persist(host);
    Some(0)
}

/// Whether the XP bar is up: the local player gained experience within
/// the last [`XP_RECENT_TICKS`] ticks. Tracked in `client_tick_pre`.
fn experience_recent(host: &dyn ClientHost) -> bool {
    let last = XP_STATE.lock().unwrap_or_else(|e| e.into_inner()).1;
    let Some(last) = last else {
        return false;
    };
    let dt = host.gui_ticks().wrapping_sub(last);
    (0..XP_RECENT_TICKS).contains(&dt)
}

/// Whether the locator bar is the current contextual bar, reconstructed
/// from the reads the API exposes: the server tracks waypoints, the XP
/// bar is not up, and no jumpable mount is being charged.
fn locator_current(host: &dyn ClientHost) -> bool {
    if !host.has_waypoints() {
        return false;
    }
    if experience_recent(host) {
        return false;
    }
    if host.jumpable_vehicle().is_some() && host.jump_riding_scale() > 0.0 {
        return false;
    }
    true
}

/// A team colour as `0xRRGGBB`, in vanilla's `ChatFormatting` values.
fn team_color_rgb(color: TeamColor) -> u32 {
    match color {
        TeamColor::Black => 0x000000,
        TeamColor::DarkBlue => 0x0000AA,
        TeamColor::DarkGreen => 0x00AA00,
        TeamColor::DarkAqua => 0x00AAAA,
        TeamColor::DarkRed => 0xAA0000,
        TeamColor::DarkPurple => 0xAA00AA,
        TeamColor::Gold => 0xFFAA00,
        TeamColor::Gray => 0xAAAAAA,
        TeamColor::DarkGray => 0x555555,
        TeamColor::Blue => 0x5555FF,
        TeamColor::Green => 0x55FF55,
        TeamColor::Aqua => 0x55FFFF,
        TeamColor::Red => 0xFF5555,
        TeamColor::LightPurple => 0xFF55FF,
        TeamColor::Yellow => 0xFFFF55,
        TeamColor::White => 0xFFFFFF,
        // `TeamColor` is `#[non_exhaustive]`; an unknown future colour
        // reads as white.
        _ => 0xFFFFFF,
    }
}

/// The player-list names by UUID, and the local player's game mode, from
/// the Tab overlay view. The draw hook reads these itself; the tick hook
/// feeds the engine's mirror from the same read.
fn tab_names(host: &dyn ClientHost, local_uuid: Option<u128>) -> (HashMap<u128, String>, Option<GameMode>) {
    let mut names: HashMap<u128, String> = HashMap::new();
    let mut local_mode: Option<GameMode> = None;
    let Ok(Some(list)) = host.client_session().client_tab_list() else {
        return (names, local_mode);
    };
    let _ = list.visit_entries(&mut |entry| {
        names.insert(entry.uuid(), entry.name().to_string());
        if Some(entry.uuid()) == local_uuid {
            local_mode = Some(entry.game_mode());
        }
        ControlFlow::Continue(())
    });
    (names, local_mode)
}

/// The team colour of each listed name, from the received scoreboard.
fn team_colors(host: &dyn ClientHost) -> HashMap<String, u32> {
    let mut teams: HashMap<String, u32> = HashMap::new();
    let Ok(Some(board)) = host.client_scoreboard() else {
        return teams;
    };
    let _ = board.visit_teams(&mut |team| {
        if let Some(color) = team.color() {
            let rgb = team_color_rgb(color);
            let _ = team.visit_members(&mut |member| {
                teams.insert(member.to_string(), rgb);
                ControlFlow::Continue(())
            });
        }
        ControlFlow::Continue(())
    });
    teams
}

/// Whether the player list is open: Tab held while playing.
fn list_open(host: &dyn ClientHost) -> bool {
    if !host.playing() {
        return false;
    }
    let Ok(mapping) = host.vanilla_key_mapping("key.playerlist") else {
        return false;
    };
    mapping.is_down(host).unwrap_or(false)
}

/// Rebuild the engine's waypoint and player-name mirrors from the live
/// session reads, and watch the local player's experience total for
/// gains (the XP bar's window).
fn poll_session(host: &mut dyn ClientHost) {
    if let Some(waypoints) = host.client_session().client_waypoints() {
        engine::clear_waypoints();
        for entry in &waypoints.entries {
            let id = match &entry.id {
                mod_api::ClientWaypointId::Uuid(u) => engine::WaypointId::Uuid(*u),
                mod_api::ClientWaypointId::Name(n) => engine::WaypointId::Name(n.clone()),
                // `ClientWaypointId` is `#[non_exhaustive]`; an unknown
                // future id draws nothing (only `Uuid` ids get heads).
                _ => engine::WaypointId::Name(String::new()),
            };
            let target = match &entry.target {
                ClientWaypointTarget::Empty => engine::WaypointTarget::Empty,
                ClientWaypointTarget::Block(p) => engine::WaypointTarget::Block([p.x, p.y, p.z]),
                ClientWaypointTarget::Chunk(c) => engine::WaypointTarget::Chunk(*c),
                ClientWaypointTarget::Azimuth(a) => engine::WaypointTarget::Azimuth(*a),
                // `ClientWaypointTarget` is `#[non_exhaustive]`; an
                // unknown future target reads as the camera position.
                _ => engine::WaypointTarget::Empty,
            };
            engine::note_waypoint(
                engine::WAYPOINT_TRACK,
                id,
                entry.style.to_string(),
                entry.color.map(|c| c as i32),
                target,
            );
        }
    } else {
        engine::clear_waypoints();
    }
    let local_uuid = host.local_player().map(|p| p.uuid());
    let (names, _) = tab_names(host, local_uuid);
    engine::clear_player_names();
    for (uuid, name) in &names {
        engine::note_player_name(*uuid, name.clone());
    }
    // XP gains: only an increase in the total counts; spending levels
    // (enchanting) lowers it and starts no window.
    if let Some(player) = host.local_player() {
        if let Some(xp) = player.experience(host as &dyn Host) {
            let mut state = XP_STATE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(last_total) = state.0 {
                if xp.total > last_total {
                    state.1 = Some(host.gui_ticks());
                }
            }
            state.0 = Some(xp.total);
        }
    }
}

/// Every usage the engine answers: `/locatorheads` and its `/lh` short
/// alias, with the same subcommands.
const REGISTERED_USAGES: &[&str] = &[
    "locatorheads",
    "locatorheads toggle",
    "locatorheads bordercolor <hex:text>",
    "locatorheads filter include <names:text>",
    "locatorheads filter exclude <names:text>",
    "locatorheads filter clear",
    "lh",
    "lh toggle",
    "lh bordercolor <hex:text>",
    "lh filter include <names:text>",
    "lh filter exclude <names:text>",
    "lh filter clear",
];

/// The settings-page cluster a setting belongs to. Every key in
/// REGISTERED_SETTINGS must map here; an unmapped key is a bug, not a
/// silent misfiling under another cluster.
fn setting_category(key: &str) -> &'static str {
    match key {
        // Display.
        "enabled" | "heads" | "head_size" => "Display",
        // Compass.
        "compass" | "compass_color" | "compass_coords" | "compass_shadow" => "Compass",
        // Borders.
        "border" | "border_style" | "border_thickness" | "static_border" => "Border",
        // Names.
        "names" | "filter_mode" => "Names",
        _ => panic!("Locator Heads setting without a cluster: {key}"),
    }
}

#[mod_api::sunrise_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        let enabled = r.register_setting(SettingSpec::toggle("enabled", "Locator Heads", true));
        let heads = r.register_setting(SettingSpec::toggle("heads", "Heads", true));
        let head_size = r.register_setting(SettingSpec::range(
            "head_size", "Head size", 1.0, 9.0, 1.0, 5.0,
        ));
        let compass = r.register_setting(SettingSpec::toggle("compass", "Compass", false));
        let compass_color = r.register_setting(SettingSpec::choice(
            "compass_color",
            "Compass colour",
            ["White", "Yellow", "Aqua", "Green", "Red", "Light purple"],
            0,
        ));
        let compass_coords = r.register_setting(SettingSpec::toggle(
            "compass_coords",
            "Compass labels: coordinates",
            false,
        ));
        let compass_shadow = r.register_setting(SettingSpec::toggle(
            "compass_shadow",
            "Compass shadow",
            true,
        ));
        let border = r.register_setting(SettingSpec::toggle("border", "Border", false));
        let border_style = r.register_setting(SettingSpec::choice(
            "border_style",
            "Border style",
            ["Team colour", "Static colour"],
            0,
        ));
        let border_thickness = r.register_setting(SettingSpec::choice(
            "border_thickness",
            "Border thickness",
            ["Thin", "Medium", "Normal", "Thick"],
            2,
        ));
        let names = r.register_setting(SettingSpec::choice(
            "names",
            "Names",
            ["Off", "Always", "Looking at", "Player list"],
            0,
        ));
        let filter_mode = r.register_setting(SettingSpec::choice(
            "filter_mode",
            "Filter",
            ["All players", "Include only", "Exclude only"],
            0,
        ));
        let static_border = r.register_setting(SettingSpec::color(
            "static_border",
            "Static border colour",
            0xFFFFFF,
        ));
        if let (
            Ok(enabled),
            Ok(heads),
            Ok(head_size),
            Ok(compass),
            Ok(compass_color),
            Ok(compass_coords),
            Ok(compass_shadow),
            Ok(border),
            Ok(border_style),
            Ok(border_thickness),
            Ok(names),
            Ok(filter_mode),
            Ok(static_border),
        ) = (
            enabled,
            heads,
            head_size,
            compass,
            compass_color,
            compass_coords,
            compass_shadow,
            border,
            border_style,
            border_thickness,
            names,
            filter_mode,
            static_border,
        ) {
            let mut keys = SETTING_KEYS.lock().unwrap_or_else(|e| e.into_inner());
            *keys = Some(SettingKeys {
                enabled,
                heads,
                head_size,
                compass,
                compass_color,
                compass_coords,
                compass_shadow,
                border,
                border_style,
                border_thickness,
                names,
                filter_mode,
                static_border,
            });
        }
        // Settings are grouped on the mod's page: what shows, the
        // compass, the borders, and the names. No cluster holds a
        // single setting.
        for key in REGISTERED_SETTINGS {
            let _ = r.categorize_setting(key, setting_category(key));
        }
    }

    fn register_client_commands(
        &self,
        _host: &mut dyn ClientHost,
        event: &mut RegisterClientCommandsEvent<'_>,
    ) {
        // The usages the engine answers, each with its executor attached,
        // so the chat box colours, completes and lists them as the game's
        // own instead of showing red. `/lh` is the short alias.
        // `Command::new` takes `&str`, so the usages are literals, not
        // formatted strings. One list, so the test can prove every
        // registered usage is answered by the engine.
        for usage in REGISTERED_USAGES {
            event
                .commands
                .push(Command::new(usage).executes_client(execute_command));
        }
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPreEvent) {
        if !host.on(engine::ID) {
            return;
        }
        load(host);
        poll_session(host);
        persist(host);
    }

    fn client_player_logging_in(
        &self,
        host: &mut dyn ClientHost,
        _event: &mut ClientPlayerLoggingInEvent,
    ) {
        {
            let mut state = XP_STATE.lock().unwrap_or_else(|e| e.into_inner());
            *state = (None, None);
        }
        engine::clear_waypoints();
        engine::clear_player_names();
        if !host.on(engine::ID) {
            return;
        }
        load(host);
        persist(host);
    }

    fn setting_changed(&self, _host: &dyn Host, _event: &mut SettingChangedEvent<'_>) {
        // No refresh here: load() re-reads the settings on every tick and
        // command, so the new value is picked up at once.
    }

    fn gui_layer_post(&self, host: &dyn ClientHost, event: &mut GuiLayerPostEvent<'_>) {
        if event.layer != "minecraft:contextual_info_bar" {
            return;
        }
        if !host.on(engine::ID) {
            return;
        }
        // Under F1 the HUD is hidden; the post hook still fires, so skip.
        if host.hud_mode() != HudMode::AllVisible {
            return;
        }
        let cfg = engine::config(&|_| None);
        if !cfg.enabled {
            return;
        }
        let Some(cam) = host.camera() else {
            return;
        };
        let draw: &mut dyn DrawContext = event.draw;
        let [w, h] = draw.size();
        let (gui_width, gui_height) = (w as i32, h as i32);

        // The compass is an independent HUD element: it draws even while
        // the XP bar is the current bar.
        if cfg.compass {
            for (letter, x) in engine::compass_letters(cam.yaw, gui_width, cfg.compass_coords) {
                draw.text(
                    letter,
                    [x as f32 - 2.0, (gui_height - 31) as f32],
                    0xFF00_0000 | cfg.compass_rgb(),
                    cfg.compass_shadow,
                );
            }
        }

        if !locator_current(host) {
            return;
        }

        // The view direction, for LOOKING_AT names.
        let (sy, cy) = (
            f64::from(cam.yaw).to_radians().sin(),
            f64::from(cam.yaw).to_radians().cos(),
        );
        let (sp, cp) = (
            f64::from(cam.pitch).to_radians().sin(),
            f64::from(cam.pitch).to_radians().cos(),
        );
        let view = [-sy * cp, -sp, cy * cp];

        let local_uuid = host.local_player().map(|p| p.uuid());
        let (names, _) = tab_names(host, local_uuid);
        let teams = team_colors(host);
        // Waypoint players: the server tracks them even when no mob is
        // loaded, so their heads come from the packet mirror, positioned
        // at the waypoint's block centre (or chunk middle / azimuth ray).
        // The local player never gets a head. A name that never arrived
        // still gets a head, with no name.
        let waypoint_players: Vec<engine::PlayerIn> = engine::waypoints()
            .iter()
            .filter_map(|wp| {
                let engine::WaypointId::Uuid(uuid) = wp.id else {
                    return None;
                };
                if Some(uuid) == local_uuid {
                    return None;
                }
                let name = names.get(&uuid).cloned().unwrap_or_default();
                let team_rgb = if name.is_empty() {
                    None
                } else {
                    teams.get(&name).copied()
                };
                Some(engine::PlayerIn {
                    name,
                    uuid: Some(uuid),
                    pos: engine::waypoint_position(&wp.target, cam.position),
                    team_rgb,
                })
            })
            .collect();

        let input = engine::FrameInput {
            cam_pos: cam.position,
            yaw: cam.yaw,
            view,
            gui_width,
            gui_height,
            list_open: list_open(host),
            players: &[],
            waypoint_players: &waypoint_players,
        };
        let marks = engine::marks(&cfg, &input);
        for mark in marks {
            let size = mark.head_size;
            // Centred on vanilla's 9x9 dot slot.
            let x = mark.x as f32 + 4.5 - size / 2.0;
            let y = mark.top as f32 + 4.5 - size / 2.0;
            if let Some(argb) = mark.border_argb {
                let t = cfg.border_px();
                draw.fill([x - t, y - t, size + 2.0 * t, t], argb);
                draw.fill([x - t, y + size, size + 2.0 * t, t], argb);
                draw.fill([x - t, y, t, size], argb);
                draw.fill([x + size, y, t, size], argb);
            }
            let headed = cfg.render_heads
                && mark.uuid.is_some_and(|uuid| {
                    draw.draw_gui(&mut |canvas: &mut dyn GuiCanvas| {
                        canvas.player_face(uuid, [x, y], size, true, false, u32::MAX)
                    })
                    .is_ok()
                });
            if !headed {
                // No skin yet, or heads off: a coloured dot with initials.
                let dot = mark.border_argb.unwrap_or(0xFF_FFFFFF);
                draw.fill([x, y, size, size], dot);
                let initials: String =
                    mark.name.chars().take(2).collect::<String>().to_ascii_uppercase();
                let w = draw.text_width(&initials);
                draw.text(
                    &initials,
                    [x + size / 2.0 - w / 2.0, y + size / 2.0 - 4.0],
                    0xFF_FFFFFF,
                    true,
                );
            }
            if mark.show_name {
                let w = draw.text_width(&mark.name);
                draw.text(
                    &mark.name,
                    [
                        mark.x as f32 + 4.5 - w / 2.0,
                        y - 10.0 + mark.name_dy,
                    ],
                    0xFF00_0000 | mark.name_rgb,
                    true,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebuild_command_line_engine_line_has_no_leading_slash() {
        let line =
            rebuild_command_line(&["lh".to_string(), "toggle".to_string()], &[]);
        assert_eq!(line, "/lh toggle");
        assert_eq!(&line[1..], "lh toggle");
    }

    #[test]
    fn setting_categories_cover_every_setting() {
        for key in REGISTERED_SETTINGS {
            assert!(!setting_category(key).is_empty(), "empty cluster for {key}");
        }
        assert_eq!(setting_category("enabled"), "Display");
        assert_eq!(setting_category("heads"), "Display");
        assert_eq!(setting_category("head_size"), "Display");
        assert_eq!(setting_category("compass"), "Compass");
        assert_eq!(setting_category("compass_color"), "Compass");
        assert_eq!(setting_category("compass_coords"), "Compass");
        assert_eq!(setting_category("compass_shadow"), "Compass");
        assert_eq!(setting_category("border"), "Border");
        assert_eq!(setting_category("border_style"), "Border");
        assert_eq!(setting_category("border_thickness"), "Border");
        assert_eq!(setting_category("static_border"), "Border");
        assert_eq!(setting_category("names"), "Names");
        assert_eq!(setting_category("filter_mode"), "Names");
    }
}
