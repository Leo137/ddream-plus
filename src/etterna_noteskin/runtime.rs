// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, Context};
use mlua::{Function, Lua, Table, Value};

use super::{NoteSkinData, NoteSkinManager};

#[derive(Clone, Debug)]
pub struct SpriteActor {
    pub texture: PathBuf,
    pub columns: usize,
    pub rows: usize,
    /// How many columns to cycle for animation. May be smaller than `columns`
    /// when Lua lists fewer frames or metrics.ini caps the cycle (e.g. 4 of 8).
    pub anim_frames: usize,
    pub base_frame: usize,
    pub rotation_radians: f32,
    pub offset: [f32; 2],
    pub zoom: [f32; 2],
    pub visible: bool,
    /// Logical texture size from a `(res WxH)` filename hint, in noteskin pixels.
    pub res_size: Option<[f32; 2]>,
    /// Seconds for one pass over the frames from `Sprite.LinearFrames`.
    pub frames_seconds: Option<f32>,
    /// Zoom set by the InitCommand (full-emulation skins only).
    pub init_zoom: [f32; 2],
    /// Mirrored horizontally / vertically by a 180° rotationy / rotationx.
    pub flip: [bool; 2],
    /// Invisible at rest: its own or a parent's InitCommand hides it.
    pub init_hidden: bool,
    /// Noteskin element this sprite was loaded as (`Tap Explosion Bright`, …).
    pub element: String,
    /// StepMania actor commands, keyed without the `Command` suffix.
    pub commands: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default)]
pub struct DrawTree {
    pub sprites: Vec<SpriteActor>,
}

pub struct LuaRuntime {
    manager: NoteSkinManager,
    /// Editor step type (`dance-single`, …) reported to gameplay-state queries.
    steps_type: std::cell::RefCell<(String, usize)>,
}

impl LuaRuntime {
    pub fn new(manager: NoteSkinManager) -> Self {
        Self {
            manager,
            steps_type: std::cell::RefCell::new((String::new(), 0)),
        }
    }

    pub fn set_steps_type(&self, steps_type: &str, columns: usize) {
        *self.steps_type.borrow_mut() = (crate::model::canonical_step_type(steps_type), columns);
    }

    pub fn load_element(
        &self,
        data: Arc<NoteSkinData>,
        button: &str,
        element: &str,
        color: &str,
    ) -> anyhow::Result<DrawTree> {
        let lua = Lua::new();
        install_prelude(&lua)?;
        let vars = lua.create_table()?;
        vars.set("Button", button)?;
        vars.set("Element", element)?;
        vars.set("SpriteOnly", false)?;
        vars.set("Color", color)?;
        vars.set("CurrentNoteSkin", data.name.as_str())?;
        vars.set("Player", "PlayerNumber_P1")?;
        vars.set("Controller", "GameController_1")?;
        lua.globals().set("__noteskin_vars", vars)?;
        let full = skin_uses_full_emulation(&data);
        lua.globals().set("__full_emulation", full)?;
        install_api(&lua, self.manager.clone(), data.clone())?;
        if !full && skin_indexes_current_style(&data) {
            // Skins such as DJMax-Seizling call GetCurrentStyle():GetStepsType()
            // while redirecting buttons. Giving every skin a style object would
            // change ones that branch on the call returning nil.
            install_gameplay_state(&lua, &self.steps_type.borrow(), &data.game)?;
        }
        if full {
            install_gameplay_state(&lua, &self.steps_type.borrow(), &data.game)?;
        }

        let mut previous = Value::Nil;
        for script in &data.loader_scripts {
            previous = execute_script(&lua, script, previous)?;
        }
        if skin_needs_color_buttons(&data) {
            // DJMax-Seizling ships white/blue/red parts and no loader of its
            // own; the redirect normally lives in the missing DJMax-Cat skin.
            // Without it every column loads the default arrow and circles.
            previous = lua
                .load(include_str!("djmax_color_redir.lua"))
                .set_name("ddream-djmax-color-redir")
                .call(previous)?;
        }
        let loader = match previous {
            Value::Table(table) => table,
            _ => return Err(anyhow!("noteskin loader did not return a table")),
        };
        lua.globals().set("__noteskin_loader", loader.clone())?;
        install_loader_recursion(&lua)?;
        let load: Function = loader
            .get("Load")
            .context("noteskin loader has no Load function")?;
        let actor: Value = match load.call(()) {
            Ok(value) => value,
            Err(error) => {
                let Ok(common) = loader.get::<Function>("CommonLoad") else {
                    return Err(error.into());
                };
                common
                    .call(())
                    .map_err(|fallback| anyhow!("{error}; CommonLoad also failed: {fallback}"))?
            }
        };
        let actor = capture_commands(&lua, actor);
        stamp_element(&lua, &actor);
        let mut tree = DrawTree::default();
        collect_actor(
            &lua,
            &self.manager,
            &data,
            actor,
            None,
            String::new(),
            ActorTransform::default(),
            &ParentState::default(),
            &mut tree,
        )?;
        Ok(tree)
    }
}

fn install_prelude(lua: &Lua) -> mlua::Result<()> {
    lua.load(
        r#"
        __actor_mt = {
          __concat = function(actor, properties)
            if type(actor) ~= "table" then return properties end
            if type(properties) ~= "table" then return actor end
            for key, value in pairs(properties) do actor[key] = value end
            return actor
          end
        }
        local function constructor(kind)
          return function(value)
            value = value or {}
            value.__kind = kind
            return setmetatable(value, __actor_mt)
          end
        end
        Def = setmetatable({}, { __index = function(_, kind) return constructor(kind) end })
        Sprite = {
          LinearFrames = function(count, duration)
            return { __linear_frames = count, __duration = duration }
          end
        }
        Var = function(name) return __noteskin_vars[name] end
        GAMESTATE = {
          IsSideJoined = function() return false end,
          GetCurrentStyle = function() return nil end,
          GetMasterPlayerNumber = function() return "PlayerNumber_P1" end,
          GetPlayerState = function()
            local options = setmetatable({}, {
              __index = function() return function() return 0 end end
            })
            return {
              GetPlayerOptionsString = function() return "" end,
              GetPlayerNumber = function() return "PlayerNumber_P1" end,
              GetPlayerOptions = function() return options end,
              GetCurrentPlayerOptions = function() return options end
            }
          end
        }
        PLAYER_1 = PLAYER_1 or "PlayerNumber_P1"
        PLAYER_2 = PLAYER_2 or "PlayerNumber_P2"
        clamp = function(value, minimum, maximum)
          return math.max(minimum, math.min(maximum, value))
        end
        scale = function(value, in_min, in_max, out_min, out_max)
          if in_max == in_min then return out_min end
          return out_min + (value - in_min) / (in_max - in_min) * (out_max - out_min)
        end
        color = function(value)
          if type(value) ~= "string" then return value end
          local hex = value:match("^#(%x+)$")
          if not hex then return value end
          local function channel(index)
            return tonumber(hex:sub(index, index + 1), 16) / 255
          end
          if #hex == 6 then
            return string.format("%f,%f,%f,1", channel(1), channel(3), channel(5))
          end
          if #hex == 8 then
            return string.format("%f,%f,%f,%f", channel(1), channel(3), channel(5), channel(7))
          end
          return value
        end
        cmd = function(...) return function() end end
        local function command_arg(value)
          if type(value) == "boolean" then return value and "true" or "false" end
          return tostring(value)
        end
        local function capture_actor_commands(actor, seen)
          if type(actor) ~= "table" or seen[actor] then return actor end
          seen[actor] = true
          for key, value in pairs(actor) do
            if type(key) == "string" and key:sub(-7):lower() == "command" and type(value) == "function" then
              local recorded = {}
              local proxy
              -- Only full-emulation skins follow chained calls and query the
              -- texture; the other skins are tuned to commands cut after the
              -- first call.
              local chain = __full_emulation
              local texture = chain and __texture_info and __texture_info(actor.Texture)
              proxy = setmetatable({}, {
                __index = function(_, name)
                  return function(_, ...)
                    local args = { ... }
                    if texture then
                      local lower = tostring(name):lower()
                      if lower == "getwidth" or lower == "getzoomedwidth" then
                        return texture.width
                      elseif lower == "getheight" or lower == "getzoomedheight" then
                        return texture.height
                      elseif lower == "getnumframes" or lower == "getnumstates" then
                        return texture.frames
                      elseif lower == "setstateproperties" and type(args[1]) == "table" then
                        local total = 0
                        for _, state in ipairs(args[1]) do
                          total = total + (tonumber(state.Delay) or 0)
                        end
                        table.insert(recorded, "setstateproperties," .. #args[1] .. "," .. total)
                        return proxy
                      end
                    end
                    local rendered = {}
                    for index = 1, select('#', ...) do
                      rendered[index] = command_arg(args[index])
                    end
                    if #rendered == 0 then
                      table.insert(recorded, tostring(name))
                    else
                      table.insert(recorded, tostring(name) .. "," .. table.concat(rendered, ","))
                    end
                    if chain then return proxy end
                    return nil
                  end
                end
              })
              pcall(value, proxy)
              actor[key] = table.concat(recorded, ";")
            elseif type(value) == "table" then
              capture_actor_commands(value, seen)
            end
          end
          return actor
        end
        function __capture_actor_commands(actor)
          return capture_actor_commands(actor, {})
        end
        "#,
    )
    .set_name("ddream-etterna-prelude")
    .exec()
}

fn install_api(lua: &Lua, manager: NoteSkinManager, data: Arc<NoteSkinData>) -> mlua::Result<()> {
    let noteskin = lua.create_table()?;

    let path_manager = manager.clone();
    let path_data = data.clone();
    noteskin.set(
        "GetPath",
        lua.create_function(
            move |_, (_self, button, element): (Value, String, String)| {
                path_manager
                    .get_path(&path_data, &button, &element)
                    .map(|path| path.to_string_lossy().to_string())
                    .map_err(mlua::Error::external)
            },
        )?,
    )?;

    for method in ["GetMetric", "GetMetricA"] {
        let metric_manager = manager.clone();
        let metric_data = data.clone();
        noteskin.set(
            method,
            lua.create_function(move |_, (_self, section, key): (Value, String, String)| {
                Ok(metric_manager
                    .get_metric(&metric_data, &section, &key)
                    .unwrap_or_default()
                    .to_owned())
            })?,
        )?;
    }
    let int_manager = manager.clone();
    let int_data = data.clone();
    noteskin.set(
        "GetMetricI",
        lua.create_function(move |_, (_self, section, key): (Value, String, String)| {
            Ok(int_manager
                .get_metric(&int_data, &section, &key)
                .and_then(|value| value.parse::<i64>().ok())
                .unwrap_or_default())
        })?,
    )?;
    let float_manager = manager.clone();
    let float_data = data.clone();
    noteskin.set(
        "GetMetricF",
        lua.create_function(move |_, (_self, section, key): (Value, String, String)| {
            Ok(float_manager
                .get_metric(&float_data, &section, &key)
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or_default())
        })?,
    )?;
    let bool_manager = manager.clone();
    let bool_data = data.clone();
    noteskin.set(
        "GetMetricB",
        lua.create_function(move |_, (_self, section, key): (Value, String, String)| {
            let value = bool_manager
                .get_metric(&bool_data, &section, &key)
                .unwrap_or_default();
            Ok(value == "1" || value.eq_ignore_ascii_case("true"))
        })?,
    )?;
    lua.globals().set("NOTESKIN", noteskin)?;

    let texture_manager = manager.clone();
    let texture_data = data.clone();
    lua.globals().set(
        "__texture_info",
        lua.create_function(move |lua, texture: Option<String>| {
            let Some(texture) = texture else {
                return Ok(Value::Nil);
            };
            let current_dir = lua
                .globals()
                .get::<Option<String>>("__actor_dir")?
                .map(PathBuf::from);
            let Some(path) =
                texture_manager.resolve_actor_path(&texture_data, current_dir.as_deref(), &texture)
            else {
                return Ok(Value::Nil);
            };
            let Some([width, height]) = texture_logical_size(&path) else {
                return Ok(Value::Nil);
            };
            let (columns, rows) = dimensions_from_name(&path);
            let info = lua.create_table()?;
            info.set("width", width / columns.max(1) as f32)?;
            info.set("height", height / rows.max(1) as f32)?;
            info.set("frames", columns.max(1) * rows.max(1))?;
            Ok(Value::Table(info))
        })?,
    )?;

    let actor_manager = manager;
    let actor_data = data;
    lua.globals().set(
        "LoadActor",
        lua.create_function(move |lua, requested: String| {
            let current_dir = lua
                .globals()
                .get::<Option<String>>("__actor_dir")?
                .map(PathBuf::from);
            let path = actor_manager
                .resolve_actor_path(&actor_data, current_dir.as_deref(), &requested)
                .ok_or_else(|| mlua::Error::external(format!("actor `{requested}` not found")))?;
            load_actor_path(lua, &path)
        })?,
    )?;
    Ok(())
}

/// Gameplay-state APIs that skins such as Clearium query while loading, to
/// pick textures for the current key mode.
fn install_gameplay_state(lua: &Lua, steps_type: &(String, usize), game: &str) -> mlua::Result<()> {
    let (name, columns) = steps_type;
    let etterna_steps_type = (!name.is_empty()).then(|| {
        let parts: Vec<String> = name
            .split('-')
            .map(|part| {
                let mut chars = part.chars();
                chars
                    .next()
                    .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
                    .unwrap_or_default()
            })
            .collect();
        format!("StepsType_{}", parts.join("_"))
    });
    let globals = lua.globals();
    globals.set("__steps_type", etterna_steps_type)?;
    globals.set("__key_mode", (*columns > 0).then(|| format!("{columns}K")))?;
    globals.set("__game_name", game)?;
    lua.load(
        r##"
        local options = setmetatable({}, {
          __index = function() return function() return 0 end end
        })
        local player_state = {
          GetPlayerOptionsString = function() return "" end,
          GetPlayerNumber = function() return "PlayerNumber_P1" end,
          GetPlayerOptions = function() return options end,
          GetCurrentPlayerOptions = function() return options end
        }
        GAMESTATE.GetPlayerState = function() return player_state end
        GAMESTATE.GetCurrentStyle = function()
          if __steps_type == nil then return nil end
          return { GetStepsType = function() return __steps_type end }
        end
        GAMESTATE.IsPlayerEnabled = function(_, player)
          return player == "PlayerNumber_P1" or player == "PlayerNumber_P2"
        end
        GAMESTATE.PlayerIsUsingModifier = function() return false end
        PLAYER_1 = PLAYER_1 or "PlayerNumber_P1"
        PLAYER_2 = PLAYER_2 or "PlayerNumber_P2"
        GAMESTATE.GetCurrentGame = function()
          return { GetName = function() return __game_name end }
        end
        GAMESTATE.GetCurrentSteps = function()
          if __steps_type == nil then return nil end
          return { GetStepsType = function() return __steps_type end }
        end
        getCurrentKeyMode = function() return __key_mode or "#K" end
        THEME = THEME or {
          GetMetric = function(_, _, key)
            if key == "ScreenHeight" then return 480 end
            if key == "ScreenWidth" then return 854 end
            return nil
          end
        }
        "##,
    )
    .set_name("ddream-gameplay-state")
    .exec()?;
    Ok(())
}

fn install_loader_recursion(lua: &Lua) -> mlua::Result<()> {
    lua.load(
        r#"
        NOTESKIN.LoadActor = function(_, button, element)
          local old_button, old_element = __noteskin_vars.Button, __noteskin_vars.Element
          __noteskin_vars.Button, __noteskin_vars.Element = button, element
          local ok, result = pcall(__noteskin_loader.Load)
          __noteskin_vars.Button, __noteskin_vars.Element = old_button, old_element
          if not ok or type(result) ~= "table" then
            return Def.Actor {}
          end
          result.__element = element
          return result
        end
        "#,
    )
    .set_name("ddream-noteskin-recursion")
    .exec()
}

fn execute_script(lua: &Lua, path: &Path, argument: Value) -> anyhow::Result<Value> {
    let source = fs::read_to_string(path)
        .with_context(|| format!("failed to read Lua actor {}", path.display()))?;
    let old_dir = lua.globals().get::<Value>("__actor_dir")?;
    lua.globals().set(
        "__actor_dir",
        path.parent()
            .unwrap_or_else(|| Path::new(""))
            .to_string_lossy()
            .to_string(),
    )?;
    let function = lua
        .load(&source)
        .set_name(path.to_string_lossy())
        .into_function()?;
    let result: mlua::Result<Value> = function.call(argument);
    if let Ok(Value::Table(table)) = &result {
        table.set(
            "__source_dir",
            path.parent()
                .unwrap_or_else(|| Path::new(""))
                .to_string_lossy()
                .to_string(),
        )?;
    }
    lua.globals().set("__actor_dir", old_dir)?;
    Ok(result?)
}

fn load_actor_path(lua: &Lua, path: &Path) -> mlua::Result<Value> {
    if path
        .extension()
        .is_some_and(|value| value.to_string_lossy().eq_ignore_ascii_case("lua"))
    {
        return execute_script(lua, path, Value::Nil).map_err(mlua::Error::external);
    }
    let actor: Table = lua
        .globals()
        .get::<Table>("Def")?
        .get::<Function>("Sprite")?
        .call(lua.create_table()?)?;
    actor.set("Texture", path.to_string_lossy().to_string())?;
    Ok(Value::Table(actor))
}

fn capture_commands(lua: &Lua, actor: Value) -> Value {
    let Ok(capture) = lua.globals().get::<Function>("__capture_actor_commands") else {
        return actor;
    };
    capture.call(actor.clone()).unwrap_or(actor)
}

fn stamp_element(lua: &Lua, actor: &Value) {
    let Value::Table(table) = actor else {
        return;
    };
    if table
        .get::<Option<String>>("__element")
        .ok()
        .flatten()
        .is_some()
    {
        return;
    }
    let Ok(vars) = lua.globals().get::<Table>("__noteskin_vars") else {
        return;
    };
    let Ok(element) = vars.get::<String>("Element") else {
        return;
    };
    let _ = table.set("__element", element);
}

const ACTOR_COMMANDS: &[&str] = &[
    "Init",
    "None",
    "HitMine",
    "Miss",
    "W1",
    "W2",
    "W3",
    "W4",
    "W5",
    "Held",
    "LetGo",
    "Judgment",
    "Bright",
    "Dim",
    "HoldingOn",
    "HoldingOff",
    "RollOn",
    "RollOff",
    "Press",
    "Lift",
];

#[derive(Default)]
struct ParentState {
    hidden: bool,
    commands: BTreeMap<String, String>,
}

/// Every `…Command`, including custom ones reached through queuecommand.
fn all_actor_commands(table: &Table) -> BTreeMap<String, String> {
    let mut commands = BTreeMap::new();
    for pair in table.pairs::<Value, Value>() {
        let Ok((Value::String(key), Value::String(value))) = pair else {
            continue;
        };
        let (Ok(key), Ok(value)) = (key.to_str(), value.to_str()) else {
            continue;
        };
        if key.len() > 7 && key[key.len() - 7..].eq_ignore_ascii_case("command") && !value.is_empty() {
            commands.insert(key[..key.len() - 7].to_ascii_lowercase(), value.to_string());
        }
    }
    commands
}

/// Final geometry an InitCommand leaves a sprite in, in noteskin pixels.
#[derive(Debug, PartialEq)]
struct InitGeometry {
    width: Option<f32>,
    height: Option<f32>,
    zoom: [f32; 2],
    halign: f32,
    valign: f32,
    x: f32,
    y: f32,
    rotation_degrees: f32,
    flip: [bool; 2],
    state_properties: Option<(usize, f32)>,
}

impl InitGeometry {
    fn parse(init: &str) -> Self {
        let mut geometry = Self {
            width: None,
            height: None,
            zoom: [1.0, 1.0],
            halign: 0.5,
            valign: 0.5,
            x: 0.0,
            y: 0.0,
            rotation_degrees: 0.0,
            flip: [false, false],
            state_properties: None,
        };
        let mut rotation_x = 0.0_f32;
        let mut rotation_y = 0.0_f32;
        for piece in init.split(';') {
            let mut args = piece.split(',').map(|arg| arg.trim().trim_matches(['\'', '"']));
            let name = args.next().unwrap_or_default().to_ascii_lowercase();
            let values: Vec<&str> = args.collect();
            let number = |index: usize| values.get(index).and_then(|value| value.parse::<f32>().ok());
            let align = |value: Option<&&str>, low: &str, high: &str| {
                let value = value.copied().unwrap_or_default();
                if let Ok(number) = value.parse::<f32>() {
                    number
                } else if value.eq_ignore_ascii_case(low) {
                    0.0
                } else if value.eq_ignore_ascii_case(high) {
                    1.0
                } else {
                    0.5
                }
            };
            match name.as_str() {
                "zoom" => {
                    if let Some(zoom) = number(0) {
                        geometry.zoom = [zoom, zoom];
                    }
                }
                "zoomx" => geometry.zoom[0] = number(0).unwrap_or(geometry.zoom[0]),
                "zoomy" => geometry.zoom[1] = number(0).unwrap_or(geometry.zoom[1]),
                "setwidth" => geometry.width = number(0).or(geometry.width),
                "setheight" => geometry.height = number(0).or(geometry.height),
                "zoomto" => {
                    geometry.width = number(0).or(geometry.width);
                    geometry.height = number(1).or(geometry.height);
                }
                "halign" => geometry.halign = number(0).unwrap_or(geometry.halign),
                "valign" => geometry.valign = number(0).unwrap_or(geometry.valign),
                "horizalign" => geometry.halign = align(values.first(), "left", "right"),
                "vertalign" => geometry.valign = align(values.first(), "top", "bottom"),
                "x" => geometry.x = number(0).unwrap_or(geometry.x),
                "y" => geometry.y = number(0).unwrap_or(geometry.y),
                "addx" => geometry.x += number(0).unwrap_or_default(),
                "addy" => geometry.y += number(0).unwrap_or_default(),
                "rotationz" => geometry.rotation_degrees = number(0).unwrap_or(geometry.rotation_degrees),
                "addrotationz" => geometry.rotation_degrees += number(0).unwrap_or_default(),
                "rotationx" => rotation_x = number(0).unwrap_or(rotation_x),
                "addrotationx" => rotation_x += number(0).unwrap_or_default(),
                "rotationy" => rotation_y = number(0).unwrap_or(rotation_y),
                "addrotationy" => rotation_y += number(0).unwrap_or_default(),
                "setstateproperties" => {
                    if let (Some(count), Some(seconds)) = (number(0), number(1)) {
                        geometry.state_properties = Some((count.max(0.0) as usize, seconds));
                    }
                }
                _ => {}
            }
        }
        let half_turn = |degrees: f32| ((degrees.rem_euclid(360.0)) - 180.0).abs() < 1.0;
        geometry.flip = [half_turn(rotation_y), half_turn(rotation_x)];
        geometry
    }
}

fn actor_commands(table: &Table) -> BTreeMap<String, String> {
    let mut commands = BTreeMap::new();
    for name in ACTOR_COMMANDS {
        let key = format!("{name}Command");
        if let Ok(Some(value)) = table.get::<Option<String>>(key.as_str()) {
            if !value.is_empty() {
                commands.insert(name.to_ascii_lowercase(), value);
            }
        }
    }
    commands
}

fn collect_actor(
    lua: &Lua,
    manager: &NoteSkinManager,
    data: &NoteSkinData,
    value: Value,
    inherited_dir: Option<&Path>,
    inherited_element: String,
    inherited: ActorTransform,
    parent: &ParentState,
    output: &mut DrawTree,
) -> anyhow::Result<()> {
    let Value::Table(table) = value else {
        return Ok(());
    };
    if table.get::<Option<bool>>("Condition")? == Some(false) {
        return Ok(());
    }
    let source_dir = table
        .get::<Option<String>>("__source_dir")?
        .map(PathBuf::from)
        .or_else(|| inherited_dir.map(Path::to_path_buf))
        .or_else(|| {
            lua.globals()
                .get::<Option<String>>("__actor_dir")
                .ok()
                .flatten()
                .map(PathBuf::from)
        });
    let kind = table.get::<Option<String>>("__kind")?.unwrap_or_default();
    let element = table
        .get::<Option<String>>("__element")?
        .filter(|value| !value.is_empty())
        .unwrap_or(inherited_element);
    let full = lua
        .globals()
        .get::<Option<bool>>("__full_emulation")
        .ok()
        .flatten()
        .unwrap_or(false);
    let mut commands = if full {
        all_actor_commands(&table)
    } else {
        actor_commands(&table)
    };
    let init_hidden = full
        && (parent.hidden || super::explosion::hidden_by_init(&commands));
    if full {
        // Commands sent to a parent frame reach its children, e.g. the
        // Bright/Dim visibility toggles on Tap Explosion wrappers.
        for (name, command) in &parent.commands {
            if name != "init" {
                commands.entry(name.clone()).or_insert_with(|| command.clone());
            }
        }
    }
    let child_state = ParentState {
        hidden: init_hidden,
        commands: if full { commands.clone() } else { BTreeMap::new() },
    };
    let local_rotation = table
        .get::<Option<f32>>("BaseRotationZ")?
        .or(table.get::<Option<f32>>("RotationZ")?)
        .unwrap_or_default()
        .to_radians();
    let local_zoom = table.get::<Option<f32>>("Zoom")?.unwrap_or(1.0);
    let half_turn = |degrees: Option<f32>| {
        degrees.is_some_and(|degrees| (degrees.rem_euclid(360.0) - 180.0).abs() < 1.0)
    };
    let (base_zoom, base_flip) = if full {
        (
            [
                table.get::<Option<f32>>("BaseZoomX")?.unwrap_or(1.0),
                table.get::<Option<f32>>("BaseZoomY")?.unwrap_or(1.0),
            ],
            [
                half_turn(table.get::<Option<f32>>("BaseRotationY")?),
                half_turn(table.get::<Option<f32>>("BaseRotationX")?),
            ],
        )
    } else {
        ([1.0, 1.0], [false, false])
    };
    let transform = ActorTransform {
        rotation: inherited.rotation + local_rotation,
        offset: [
            inherited.offset[0] + table.get::<Option<f32>>("X")?.unwrap_or_default(),
            inherited.offset[1] + table.get::<Option<f32>>("Y")?.unwrap_or_default(),
        ],
        zoom: [
            inherited.zoom[0]
                * table.get::<Option<f32>>("ZoomX")?.unwrap_or(local_zoom)
                * base_zoom[0],
            inherited.zoom[1]
                * table.get::<Option<f32>>("ZoomY")?.unwrap_or(local_zoom)
                * base_zoom[1],
        ],
        flip: [
            inherited.flip[0] ^ base_flip[0],
            inherited.flip[1] ^ base_flip[1],
        ],
    };
    let texture = table.get::<Option<String>>("Texture")?;
    if kind.eq_ignore_ascii_case("Sprite") || (kind.is_empty() && texture.is_some()) {
        if let Some(texture) = texture {
            if let Some(resolved) =
                manager.resolve_actor_path(data, source_dir.as_deref(), &texture)
            {
                // A noteskin Tap Lift replaces the shared animlift.png sheet.
                // Skins without their own lift still draw that 4×1 graphic.
                let (path, animlift) = noteskin_lift_texture(&element, resolved);
                let (mut columns, mut rows) = if animlift {
                    (4, 1)
                } else {
                    dimensions_from_name(&path)
                };
                let numbered = numbered_frame_count(&table);
                let declared = if numbered >= 2 {
                    Some(numbered)
                } else {
                    linear_frame_count(&table).map(|count| count.max(1))
                };
                if columns <= 1 && rows <= 1 {
                    if let Some(count) = declared {
                        columns = count.max(1);
                        rows = 1;
                    }
                }
                let metric_length = element_animation_length(lua, manager, data)?;
                let mut anim_frames =
                    animation_frame_count(columns, rows, declared, numbered >= 2, metric_length);
                if animlift {
                    anim_frames = 4;
                }
                let mut res_size = res_hint_from_name(&path);
                let mut frames_seconds = table
                    .get::<Option<Table>>("Frames")
                    .ok()
                    .flatten()
                    .and_then(|frames| frames.get::<Option<f32>>("__duration").ok().flatten())
                    .filter(|seconds| *seconds > 0.0);
                let mut rotation = transform.rotation;
                let mut offset = transform.offset;
                let mut init_zoom = [1.0, 1.0];
                let mut flip = [false, false];
                if full {
                    let geometry =
                        InitGeometry::parse(commands.get("init").map_or("", String::as_str));
                    if let Some((count, seconds)) = geometry.state_properties {
                        anim_frames = count.clamp(1, columns.max(1) * rows.max(1));
                        frames_seconds = (seconds > 0.0).then_some(seconds);
                    }
                    if let Some([texture_w, texture_h]) = texture_logical_size(&path) {
                        let cell = [
                            texture_w / columns.max(1) as f32,
                            texture_h / rows.max(1) as f32,
                        ];
                        let base = [
                            geometry.width.unwrap_or(cell[0]),
                            geometry.height.unwrap_or(cell[1]),
                        ];
                        res_size =
                            Some([base[0] * columns.max(1) as f32, base[1] * rows.max(1) as f32]);
                        let zoomed = [base[0] * geometry.zoom[0], base[1] * geometry.zoom[1]];
                        let mut shift = [
                            (0.5 - geometry.halign) * zoomed[0],
                            (0.5 - geometry.valign) * zoomed[1],
                        ];
                        if geometry.flip[0] {
                            shift[0] = -shift[0];
                        }
                        if geometry.flip[1] {
                            shift[1] = -shift[1];
                        }
                        let angle = geometry.rotation_degrees.to_radians();
                        let (sin, cos) = angle.sin_cos();
                        offset[0] += geometry.x + shift[0] * cos - shift[1] * sin;
                        offset[1] += geometry.y + shift[0] * sin + shift[1] * cos;
                        rotation += angle;
                    }
                    init_zoom = geometry.zoom;
                    flip = [
                        geometry.flip[0] ^ transform.flip[0],
                        geometry.flip[1] ^ transform.flip[1],
                    ];
                    if transform.flip[0] {
                        offset[0] = -offset[0];
                    }
                    if transform.flip[1] {
                        offset[1] = -offset[1];
                    }
                }
                output.sprites.push(SpriteActor {
                    res_size,
                    frames_seconds,
                    init_zoom,
                    flip,
                    init_hidden,
                    texture: path,
                    columns,
                    rows,
                    anim_frames,
                    base_frame: actor_frame(&table),
                    rotation_radians: rotation,
                    offset,
                    zoom: transform.zoom,
                    visible: table.get::<Option<bool>>("Visible")?.unwrap_or(true),
                    element: element.clone(),
                    commands: commands.clone(),
                });
            }
        }
    }
    for pair in table.sequence_values::<Value>() {
        collect_actor(
            lua,
            manager,
            data,
            pair?,
            source_dir.as_deref(),
            element.clone(),
            transform,
            &child_state,
            output,
        )?;
    }
    // StepMania 5 often stores child actors in a named `children` table
    // instead of (or in addition to) the array part, e.g. Delta / Wafles receptors.
    for key in ["children", "Children"] {
        if let Some(child) = table.get::<Option<Value>>(key)? {
            collect_actor(
                lua,
                manager,
                data,
                child,
                source_dir.as_deref(),
                element.clone(),
                transform,
                &child_state,
                output,
            )?;
        }
    }
    Ok(())
}

fn linear_frame_count(table: &Table) -> Option<usize> {
    table
        .get::<Option<Table>>("Frames")
        .ok()
        .flatten()
        .and_then(|frames| {
            frames
                .get::<Option<usize>>("__linear_frames")
                .ok()
                .flatten()
        })
}

fn numbered_frame_count(table: &Table) -> usize {
    let mut count = 0;
    for index in 0..256 {
        let key = format!("Frame{index:04}");
        match table.get::<Option<Value>>(key.as_str()) {
            Ok(Some(_)) => count += 1,
            _ => break,
        }
    }
    count
}

pub fn animation_frame_count(
    columns: usize,
    rows: usize,
    declared_frames: Option<usize>,
    numbered_explicit: bool,
    metric_length: Option<f64>,
) -> usize {
    let columns = columns.max(1);
    let cells = columns.saturating_mul(rows.max(1));
    if numbered_explicit {
        return declared_frames.unwrap_or(columns).clamp(1, columns);
    }
    let metric_frames = integer_animation_frames(metric_length, columns);
    // 8x8 sheets often pack a 4-frame tap on the left and ghost/addition
    // frames on the right. TapNoteAnimationLength=4 selects that left half.
    if let Some(metric) = metric_frames {
        if metric.saturating_mul(2) == columns {
            return metric;
        }
    }
    if let Some(count) = declared_frames {
        // A 4x2 mine declares 8 linear frames. Those run across both rows.
        return count.clamp(1, cells);
    }
    metric_frames.unwrap_or(columns)
}

fn integer_animation_frames(metric_length: Option<f64>, columns: usize) -> Option<usize> {
    let length = metric_length?;
    if length >= 1.0 && (length - length.round()).abs() < 1e-6 {
        Some((length.round() as usize).clamp(1, columns.max(1)))
    } else {
        None
    }
}

fn animation_length_metric_key(element: &str) -> String {
    let mut name = String::new();
    for word in element.split_whitespace() {
        if matches!(
            word,
            "Active" | "Inactive" | "Bright" | "Dim" | "Go" | "Ready"
        ) {
            continue;
        }
        name.push_str(word);
    }
    if name.is_empty() {
        name.push_str("TapNote");
    }
    name.push_str("AnimationLength");
    name
}

fn element_animation_length(
    lua: &Lua,
    manager: &NoteSkinManager,
    data: &NoteSkinData,
) -> anyhow::Result<Option<f64>> {
    let element: String = lua
        .globals()
        .get::<Table>("__noteskin_vars")
        .ok()
        .and_then(|vars| vars.get("Element").ok())
        .unwrap_or_default();
    let key = animation_length_metric_key(&element);
    Ok(manager
        .get_metric(data, "NoteDisplay", &key)
        .and_then(|value| value.split_whitespace().next()?.parse().ok()))
}

fn actor_frame(table: &Table) -> usize {
    if let Ok(Some(frame)) = table.get::<Option<usize>>("Frame0000") {
        return frame;
    }
    let Ok(Some(frames)) = table.get::<Option<Table>>("Frames") else {
        return 0;
    };
    if let Ok(Some(frame)) = frames.get::<Option<usize>>("Frame") {
        return frame;
    }
    frames
        .get::<Table>(1)
        .ok()
        .and_then(|first| first.get::<Option<usize>>("Frame").ok().flatten())
        .unwrap_or_default()
}

#[derive(Clone, Copy)]
struct ActorTransform {
    rotation: f32,
    offset: [f32; 2],
    zoom: [f32; 2],
    flip: [bool; 2],
}

impl Default for ActorTransform {
    fn default() -> Self {
        Self {
            rotation: 0.0,
            offset: [0.0; 2],
            zoom: [1.0; 2],
            flip: [false, false],
        }
    }
}

/// Prefer a noteskin's own Tap Lift. The shared common fallback sheet is
/// replaced by `graphics/common/animlift.png` (4 columns × 1 row).
fn noteskin_lift_texture(element: &str, path: PathBuf) -> (PathBuf, bool) {
    if !element.eq_ignore_ascii_case("Tap Lift") || !is_common_fallback_lift(&path) {
        return (path, false);
    }
    let Some(animlift) = crate::bundled_assets::find_graphics_root()
        .map(|root| root.join("common").join("animlift.png"))
        .filter(|path| path.is_file())
    else {
        return (path, false);
    };
    (animlift, true)
}

fn is_common_fallback_lift(path: &Path) -> bool {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if !stem.starts_with("fallback tap lift") {
        return false;
    }
    let mut ancestors = path.ancestors();
    let _ = ancestors.next();
    let parent = ancestors.next().and_then(|dir| dir.file_name());
    let grandparent = ancestors.next().and_then(|dir| dir.file_name());
    parent.is_some_and(|name| name.eq_ignore_ascii_case("common"))
        && grandparent.is_some_and(|name| name.eq_ignore_ascii_case("common"))
}

/// Skins drawn with full StepMania actor semantics: `(res WxH)` sprites, or
/// scripts that query gameplay state to lay themselves out. Other skins keep
/// the simplified loader they were tuned against.
/// The loader indexes `GetCurrentStyle()` immediately, so a nil result
/// aborts every element. Pump's default skin only reads the style when it
/// is non-nil and must keep the nil.
fn skin_indexes_current_style(data: &NoteSkinData) -> bool {
    let Some(dir) = data.search_dirs.first() else {
        return false;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        path.extension()
            .is_some_and(|value| value.eq_ignore_ascii_case("lua"))
            && fs::read_to_string(&path)
                .is_ok_and(|source| source.contains("GetCurrentStyle():GetStepsType()"))
    })
}

/// White/blue/red part files and no loader of its own: the DJMax-Cat redirect.
fn skin_needs_color_buttons(data: &NoteSkinData) -> bool {
    let Some(dir) = data.search_dirs.first() else {
        return false;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    let mut white = false;
    let mut blue = false;
    let mut red = false;
    let mut loader = false;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        white |= name.starts_with("white tap note");
        blue |= name.starts_with("blue tap note");
        red |= name.starts_with("red tap note");
        loader |= name == "noteskin.lua";
    }
    white && blue && red && !loader
}

pub fn skin_uses_full_emulation(data: &NoteSkinData) -> bool {
    // These skins place every sprite from its InitCommand.
    if skin_indexes_current_style(data) {
        return true;
    }
    // Etterna's pop'n default tints, scales, and flips bars in InitCommand.
    if data.game.eq_ignore_ascii_case("popn") {
        return true;
    }
    let Some(dir) = data.search_dirs.first() else {
        return false;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        if res_hint_from_name(&path).is_some() {
            return true;
        }
        path.extension()
            .is_some_and(|value| value.eq_ignore_ascii_case("lua"))
            && fs::read_to_string(&path).is_ok_and(|source| {
                source.contains("GetCurrentSteps") || source.contains("getCurrentKeyMode")
            })
    })
}

/// `(doubleres)` images are stored at double density and drawn at half size.
fn doubleres_scale(path: &Path) -> f32 {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().contains("doubleres"))
        .then_some(0.5)
        .unwrap_or(1.0)
}

/// Texture size in noteskin pixels: the `(res WxH)` hint, else the image size.
fn texture_logical_size(path: &Path) -> Option<[f32; 2]> {
    let scale = doubleres_scale(path);
    res_hint_from_name(path)
        .or_else(|| {
            image::image_dimensions(path)
                .ok()
                .map(|(width, height)| [width as f32, height as f32])
        })
        .map(|size| [size[0] * scale, size[1] * scale])
}

/// Logical texture size from a StepMania `(res WxH)` filename hint.
pub fn res_hint_from_name(path: &Path) -> Option<[f32; 2]> {
    let name = path.file_stem()?.to_string_lossy().to_ascii_lowercase();
    let start = name.find("(res ")? + "(res ".len();
    let rest = &name[start..];
    let (size, _) = rest.split_once(')')?;
    let (width, height) = size.trim().split_once('x')?;
    let width: f32 = width.trim().parse().ok()?;
    let height: f32 = height.trim().parse().ok()?;
    (width > 0.0 && height > 0.0).then_some([width, height])
}

fn dimensions_from_name(path: &Path) -> (usize, usize) {
    let name = path
        .file_stem()
        .map(|value| value.to_string_lossy())
        .unwrap_or_default();
    let mut after_res = false;
    for word in name.split(|character: char| {
        character.is_whitespace() || matches!(character, '(' | ')' | '[' | ']')
    }) {
        if std::mem::take(&mut after_res) {
            continue;
        }
        if word.eq_ignore_ascii_case("res") {
            after_res = true;
            continue;
        }
        let Some((columns, rows)) = word.split_once('x') else {
            continue;
        };
        if let (Ok(columns), Ok(rows)) = (columns.parse(), rows.parse()) {
            return (columns, rows);
        }
    }
    (1, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animation_length_metric_caps_sheet_columns() {
        assert_eq!(animation_frame_count(8, 1, None, false, Some(4.0)), 4);
        assert_eq!(animation_frame_count(8, 1, Some(8), false, Some(4.0)), 4);
        assert_eq!(animation_frame_count(8, 1, Some(8), false, Some(2.0)), 8);
        assert_eq!(animation_frame_count(12, 1, Some(12), true, Some(3.0)), 12);
        assert_eq!(animation_frame_count(8, 1, None, false, Some(0.25)), 8);
        assert_eq!(animation_frame_count(8, 1, None, false, Some(0.0)), 8);
        assert_eq!(animation_frame_count(8, 1, None, false, Some(3.0)), 3);
        assert_eq!(animation_frame_count(4, 2, Some(8), false, Some(1.0)), 8);
    }

    #[test]
    fn init_geometry_reads_size_alignment_and_flips() {
        let geometry = InitGeometry::parse(
            "setwidth,64;setheight,20.5;zoom,0.5;halign,1;addx,32;rotationx,180;setstateproperties,16,0.25",
        );
        assert_eq!(geometry.width, Some(64.0));
        assert_eq!(geometry.height, Some(20.5));
        assert_eq!(geometry.zoom, [0.5, 0.5]);
        assert_eq!(geometry.halign, 1.0);
        assert_eq!(geometry.x, 32.0);
        assert_eq!(geometry.flip, [false, true]);
        assert_eq!(geometry.state_properties, Some((16, 0.25)));
        let laser = InitGeometry::parse("valign,1;diffusealpha,0;addrotationz,180");
        assert_eq!(laser.valign, 1.0);
        assert_eq!(laser.rotation_degrees, 180.0);
        assert_eq!(laser.flip, [false, false]);
    }

    #[test]
    fn res_hint_is_a_logical_size_not_a_frame_sheet() {
        let path = Path::new("_InnerNote (res 64x16).png");
        assert_eq!(dimensions_from_name(path), (1, 1));
        assert_eq!(res_hint_from_name(path), Some([64.0, 16.0]));
        let sheet = Path::new("note_conflict 4x4 (res 512x512).png");
        assert_eq!(dimensions_from_name(sheet), (4, 4));
        assert_eq!(res_hint_from_name(Path::new("_arrow 1x8 (doubleres).png")), None);
    }

    #[test]
    fn parses_doubleres_sheet_dimensions() {
        assert_eq!(
            dimensions_from_name(Path::new("_Down Tap Note 8x8 (doubleres).png")),
            (8, 8)
        );
        assert_eq!(
            dimensions_from_name(Path::new("_arrow 1x8 (doubleres).png")),
            (1, 8)
        );
    }

    #[test]
    fn loads_default_kb7_strip_actor() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        let manager = NoteSkinManager::new(root);
        let data = manager.load("kb7", "default").expect("kb7/default");
        let runtime = LuaRuntime::new(manager);
        let tree = runtime
            .load_element(data, "Key1", "Tap Note", "4th")
            .expect("Key1 tap note");
        assert!(!tree.sprites.is_empty());
        assert!(tree.sprites[0].texture.is_file());
    }

    #[test]
    fn loads_default_popn_bars_with_lane_tints() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        let manager = NoteSkinManager::new(root);
        let data = manager.load("popn", "default").expect("popn/default");
        assert!(skin_uses_full_emulation(&data));
        let runtime = LuaRuntime::new(manager);
        runtime.set_steps_type("pnm-nine", 9);
        let white = runtime
            .load_element(data.clone(), "Left White", "Tap Note", "4th")
            .expect("left white tap");
        let red = runtime
            .load_element(data.clone(), "Red", "Tap Note", "4th")
            .expect("red tap");
        let receptor = runtime
            .load_element(data, "Right Blue", "Receptor", "4th")
            .expect("right blue receptor");
        assert!(!white.sprites.is_empty());
        assert!(!red.sprites.is_empty());
        assert!(!receptor.sprites.is_empty());
        let white_init = white.sprites[0]
            .commands
            .get("init")
            .expect("white tap InitCommand");
        let red_init = red.sprites[0]
            .commands
            .get("init")
            .expect("red tap InitCommand");
        assert!(white_init.contains("diffuse"), "{white_init}");
        assert!(red_init.contains("diffuse"), "{red_init}");
        assert_ne!(white_init, red_init);
        assert!(white.sprites[0].init_zoom[0] < 0.6);
    }

    #[test]
    fn loads_standard_popn_pills_and_round_receptors() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        let manager = NoteSkinManager::new(root);
        let data = manager
            .load("popn", "standard-popn")
            .expect("popn/standard-popn");
        let runtime = LuaRuntime::new(manager);
        runtime.set_steps_type("pnm-nine", 9);
        let white = runtime
            .load_element(data.clone(), "Left White", "Tap Note", "4th")
            .expect("left white tap");
        let red = runtime
            .load_element(data.clone(), "Red", "Tap Note", "4th")
            .expect("red tap");
        let receptor = runtime
            .load_element(data.clone(), "Right Blue", "Receptor", "4th")
            .expect("right blue receptor");
        let hold = runtime
            .load_element(data.clone(), "Left Yellow", "Hold Body Active", "4th")
            .expect("yellow hold");
        let red_hold = runtime
            .load_element(data.clone(), "Red", "Hold Body Active", "4th")
            .expect("red hold");
        let roll = runtime
            .load_element(data.clone(), "Left Yellow", "Roll Body Active", "4th")
            .expect("yellow roll");
        let red_roll = runtime
            .load_element(data.clone(), "Red", "Roll Body Active", "4th")
            .expect("red roll");
        let cap = runtime
            .load_element(data.clone(), "Left Yellow", "Hold Bottomcap Active", "4th")
            .expect("yellow hold cap");
        let topcap = runtime
            .load_element(data.clone(), "Left Yellow", "Hold Topcap Active", "4th")
            .expect("yellow hold topcap");
        let lift = runtime
            .load_element(data.clone(), "Left Yellow", "Tap Lift", "4th")
            .expect("yellow lift");
        let mine = runtime
            .load_element(data, "Right Blue", "Tap Mine", "4th")
            .expect("blue mine");
        assert!(
            white.sprites.len() >= 2,
            "tap note should include the shine"
        );
        assert!(red.sprites.len() >= 2, "tap note should include the shine");
        assert!(
            receptor.sprites.len() >= 2,
            "receptor should include the rim"
        );
        assert!(!hold.sprites.is_empty());
        assert!(!roll.sprites.is_empty());
        assert!(lift.sprites.len() >= 2, "lift should include the cross");
        assert!(!mine.sprites.is_empty(), "mine should load a sprite");
        assert!(hold.sprites[0]
            .texture
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains("_holdbody yellow")));
        assert!(red_hold.sprites[0]
            .texture
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains("_holdbody red")));
        assert_ne!(hold.sprites[0].texture, red_hold.sprites[0].texture);
        assert!(roll.sprites[0]
            .texture
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains("_rollbody yellow")));
        assert!(red_roll.sprites[0]
            .texture
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains("_rollbody red")));
        assert_ne!(roll.sprites[0].texture, red_roll.sprites[0].texture);
        assert!(lift.sprites[0]
            .texture
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains("_lift")));
        assert!(mine.sprites[0]
            .texture
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains("_mine")));
        let (mine_w, mine_h) =
            image::image_dimensions(&mine.sprites[0].texture).expect("mine texture size");
        assert_eq!(
            (mine_w, mine_h),
            (128, 128),
            "mine must stay 128x128 so the doubleres art stays sharp"
        );
        assert_eq!(
            hold.sprites[0].res_size,
            Some([32.0, 32.0]),
            "hold bodies must be 32px so they fit Etterna pop'n columns"
        );
        assert_eq!(
            roll.sprites[0].res_size,
            Some([32.0, 32.0]),
            "roll bodies must be 32px so they fit Etterna pop'n columns"
        );
        assert!(cap.sprites[0]
            .texture
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains("_holdcap yellow")));
        let (cap_w, cap_h) =
            image::image_dimensions(&cap.sprites[0].texture).expect("hold cap texture size");
        assert!(
            cap_h < cap_w,
            "hold cap {cap_w}x{cap_h} must be shorter than it is wide"
        );
        assert!(
            topcap.sprites.is_empty(),
            "hold topcap should stay blank so the body does not cover the head"
        );
        let white_init = white.sprites[0]
            .commands
            .get("init")
            .expect("white tap InitCommand");
        let red_init = red.sprites[0]
            .commands
            .get("init")
            .expect("red tap InitCommand");
        assert!(white_init.contains("diffuse"), "{white_init}");
        assert!(red_init.contains("diffuse"), "{red_init}");
        assert_ne!(white_init, red_init);
        assert!(white.sprites[0]
            .texture
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains("_note")));
        let white_note_init = white.sprites[0]
            .commands
            .get("init")
            .expect("white tap InitCommand");
        assert!(
            white_note_init.contains("basezoom"),
            "tap notes must basezoom to fit Etterna's 32px pop'n columns: {white_note_init}"
        );
        assert!(receptor.sprites.iter().any(|sprite| {
            sprite
                .texture
                .file_name()
                .is_some_and(|name| name.to_string_lossy().contains("_rim"))
        }));
        for sprite in &receptor.sprites {
            let name = sprite
                .texture
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.contains("_receptor") || name.contains("_rim") || name.contains("_flash") {
                let (width, height) = image::image_dimensions(&sprite.texture)
                    .unwrap_or_else(|_| panic!("receptor texture size {name}"));
                assert_eq!(
                    (width, height),
                    (128, 128),
                    "{name} must stay 128x128 so doubleres receptors keep a 64px logical size"
                );
            }
        }
    }

    #[test]
    fn loads_default_dance_and_pump_editor_elements() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        for (game, skin, button) in [
            ("dance", "default", "Down"),
            ("pump", "default", "Center"),
            ("popn", "default", "Left White"),
            ("popn", "default", "Red"),
            ("popn", "standard-popn", "Left White"),
            ("popn", "standard-popn", "Red"),
        ] {
            let manager = NoteSkinManager::new(root.clone());
            let data = manager.load(game, skin).expect("default skin");
            let runtime = LuaRuntime::new(manager);
            for element in [
                "Tap Note",
                "Receptor",
                "Hold Body Active",
                "Hold Bottomcap Active",
            ] {
                let tree = runtime
                    .load_element(data.clone(), button, element, "4th")
                    .unwrap_or_else(|error| panic!("{game}/{skin}/{button} {element}: {error:#}"));
                assert!(
                    !tree.sprites.is_empty(),
                    "{game}/{skin}/{button} {element} returned no sprites"
                );
            }
        }
    }

    #[test]
    fn dance_loader_rotation_is_inherited_by_actor_frame_sprites() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        let manager = NoteSkinManager::new(root);
        // Delta's receptor is an ActorFrame. NoteSkin.lua sets BaseRotationZ on
        // that frame; the child sprites have to inherit it.
        let data = manager.load("dance", "Delta").expect("dance/Delta");
        let runtime = LuaRuntime::new(manager);
        let tree = runtime
            .load_element(data, "Left", "Receptor", "4th")
            .expect("left receptor");
        assert!(
            tree.sprites.len() >= 2,
            "receptor actor frame produced {:?}",
            tree.sprites
                .iter()
                .map(|sprite| sprite.texture.display().to_string())
                .collect::<Vec<_>>()
        );
        assert!(tree.sprites.iter().all(|sprite| {
            (sprite.rotation_radians - std::f32::consts::FRAC_PI_2).abs() < 1e-5
        }));
    }

    #[test]
    fn loads_reported_broken_dance_skins() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        for skin in [
            "Delta",
            "cirx",
            "periwinkle-inf-flash",
            "standard-note",
            "Wafles3-Fixed",
            "flashymatrasubtleholds",
        ] {
            if !root.join("dance").join(skin).is_dir() {
                continue;
            }
            let manager = NoteSkinManager::new(root.clone());
            let data = manager
                .load("dance", skin)
                .unwrap_or_else(|error| panic!("{skin} load: {error:#}"));
            let runtime = LuaRuntime::new(manager);
            for (button, element) in [
                ("Left", "Tap Note"),
                ("Down", "Tap Note"),
                ("Left", "Receptor"),
                ("Left", "Hold Body Active"),
            ] {
                let tree = runtime
                    .load_element(data.clone(), button, element, "4th")
                    .unwrap_or_else(|error| panic!("{skin} {button} {element}: {error:#}"));
                assert!(
                    !tree.sprites.is_empty(),
                    "{skin} {button} {element} returned no sprites"
                );
                assert!(
                    tree.sprites.iter().all(|sprite| sprite.texture.is_file()),
                    "{skin} {button} {element} missing texture file"
                );
                if element == "Tap Note" {
                    assert!(
                        tree.sprites[0].texture.file_name().is_some_and(|name| {
                            name.to_string_lossy()
                                .to_ascii_lowercase()
                                .contains("tap note")
                        }),
                        "{skin} {button} loaded {}",
                        tree.sprites[0].texture.display()
                    );
                    let rotates_down_arrow = matches!(
                        skin,
                        "Delta" | "Wafles3-Fixed" | "flashymatrasubtleholds"
                    );
                    if rotates_down_arrow {
                        let expected = match button {
                            "Left" => 90.0_f32,
                            "Down" => 0.0,
                            _ => 0.0,
                        };
                        assert!(
                            (tree.sprites[0].rotation_radians.to_degrees() - expected).abs() < 1e-3,
                            "{skin} {button} rotation {} != {expected}",
                            tree.sprites[0].rotation_radians.to_degrees()
                        );
                    }
                }
                if element == "Hold Body Active" {
                    assert!(
                        tree.sprites[0].texture.file_name().is_some_and(|name| {
                            name.to_string_lossy()
                                .to_ascii_lowercase()
                                .contains("hold body")
                        }),
                        "{skin} hold loaded {}",
                        tree.sprites[0].texture.display()
                    );
                }
                if skin == "Delta" && element == "Tap Note" {
                    assert_eq!(tree.sprites[0].columns, 12, "delta color sheet");
                    assert_eq!(tree.sprites[0].rows, 8, "delta color sheet");
                    assert_eq!(tree.sprites[0].anim_frames, 12);
                }
                if skin == "Wafles3-Fixed" && element == "Tap Note" {
                    assert_eq!((tree.sprites[0].columns, tree.sprites[0].rows), (1, 8));
                }
                if skin == "flashymatrasubtleholds" && element == "Tap Note" {
                    assert_eq!((tree.sprites[0].columns, tree.sprites[0].rows), (8, 8));
                    assert_eq!(tree.sprites[0].anim_frames, 8);
                }
            }
        }
    }

    #[test]
    fn standard_solo_roll_uses_zigzag_parts() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        if !root.join("dance").join("standard-solo").is_dir() {
            return;
        }
        let manager = NoteSkinManager::new(root);
        let data = manager
            .load("dance", "standard-solo")
            .expect("standard-solo");
        let runtime = LuaRuntime::new(manager);
        for (element, file) in [
            ("Roll Body Active", "rollbody.png"),
            ("Roll Body Inactive", "rollbody.png"),
            ("Roll Topcap Active", "rollhead.png"),
            ("Roll Bottomcap Active", "rolltail.png"),
            ("Roll Tail Active", "rolltail.png"),
        ] {
            let tree = runtime
                .load_element(data.clone(), "Up", element, "4th")
                .unwrap_or_else(|error| panic!("{element}: {error:#}"));
            assert_eq!(tree.sprites.len(), 1, "{element}");
            assert!(
                tree.sprites[0]
                    .texture
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case(file)),
                "{element} loaded {}",
                tree.sprites[0].texture.display()
            );
            assert!(
                tree.sprites[0].rotation_radians.abs() < 1e-5,
                "{element} should stay vertical"
            );
        }
        let head = runtime
            .load_element(data, "Up", "Roll Head Active", "4th")
            .expect("roll head");
        assert!(
            head.sprites[0]
                .texture
                .file_name()
                .is_some_and(|name| name.to_string_lossy().to_ascii_lowercase().contains("tap")),
            "roll head should stay the arrow, got {}",
            head.sprites[0].texture.display()
        );
    }

    #[test]
    fn standard_solo_lifts_stay_diagonal() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        if !root.join("dance").join("standard-solo").is_dir() {
            return;
        }
        let manager = NoteSkinManager::new(root);
        let data = manager
            .load("dance", "standard-solo")
            .expect("standard-solo");
        let runtime = LuaRuntime::new(manager);
        for button in ["Left", "UpLeft", "Down", "Up", "UpRight", "Right"] {
            let tree = runtime
                .load_element(data.clone(), button, "Tap Lift", "4th")
                .unwrap_or_else(|error| panic!("{button} lift: {error:#}"));
            assert!(
                tree.sprites
                    .iter()
                    .all(|sprite| sprite.rotation_radians.abs() < 1e-5),
                "{button} lift was rotated"
            );
        }
    }

    #[test]
    fn noteskin_lift_graphic_replaces_animlift() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        let fallback_root = tempfile::tempdir().expect("fallback noteskin");
        let skin_dir = fallback_root.path().join("dance").join("NoLift");
        std::fs::create_dir_all(&skin_dir).expect("skin dir");
        std::fs::write(
            skin_dir.join("metrics.ini"),
            "[Global]\nFallbackNoteSkin=common\n",
        )
        .expect("metrics");
        let manager =
            NoteSkinManager::with_roots(vec![fallback_root.path().to_path_buf(), root.clone()]);
        let standard = manager.load("dance", "NoLift").expect("fallback lift skin");
        let runtime = LuaRuntime::new(manager);
        let lift = runtime
            .load_element(standard, "Down", "Tap Lift", "4th")
            .expect("fallback lift");
        assert_eq!(lift.sprites.len(), 1);
        assert!(
            lift.sprites[0]
                .texture
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("animlift.png")),
            "a skin with no lift art should use animlift, loaded {}",
            lift.sprites[0].texture.display()
        );
        assert_eq!((lift.sprites[0].columns, lift.sprites[0].rows), (4, 1));
        assert_eq!(lift.sprites[0].anim_frames, 4);

        if root.join("dance").join("default").is_dir() {
            let manager = NoteSkinManager::new(root);
            let skinned = manager.load("dance", "default").expect("dance/default");
            let runtime = LuaRuntime::new(manager);
            let lift = runtime
                .load_element(skinned, "Down", "Tap Lift", "4th")
                .expect("skinned lift");
            assert!(
                lift.sprites.iter().any(|sprite| {
                    sprite
                        .texture
                        .file_name()
                        .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("lift.png"))
                }),
                "expected the noteskin lift, got {:?}",
                lift.sprites
                    .iter()
                    .map(|sprite| sprite.texture.display().to_string())
                    .collect::<Vec<_>>()
            );
            assert!(
                lift.sprites.iter().all(|sprite| {
                    sprite.texture.file_name().is_some_and(|name| {
                        !name.eq_ignore_ascii_case("animlift.png")
                            && !name
                                .to_string_lossy()
                                .to_ascii_lowercase()
                                .starts_with("fallback tap lift")
                    })
                }),
                "noteskin lift should replace animlift.png"
            );
        }
    }

    fn standard_solo_mine_uses_eight_animmine_frames() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        if !root.join("dance").join("standard-solo").is_dir() {
            return;
        }
        let manager = NoteSkinManager::new(root);
        let data = manager
            .load("dance", "standard-solo")
            .expect("standard-solo");
        let runtime = LuaRuntime::new(manager);
        let tree = runtime
            .load_element(data, "Left", "Tap Mine", "4th")
            .expect("tap mine");
        assert_eq!(tree.sprites.len(), 1);
        let mine = &tree.sprites[0];
        assert!(
            mine.texture
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("_Down Tap Mine 4x2.png")),
            "loaded {}",
            mine.texture.display()
        );
        assert_eq!((mine.columns, mine.rows), (4, 2));
        assert_eq!(mine.anim_frames, 8);
        assert!(mine.rotation_radians.abs() < 1e-5);
    }

    fn standard_solo_receptors_match_hudarrow_directions() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        if !root.join("dance").join("standard-solo").is_dir() {
            return;
        }
        let manager = NoteSkinManager::new(root);
        let data = manager
            .load("dance", "standard-solo")
            .expect("standard-solo");
        let runtime = LuaRuntime::new(manager);
        let cases = [
            ("Left", "receptor-hudarrow", 90.0_f32),
            ("Down", "receptor-hudarrow", 0.0),
            ("Up", "receptor-hudarrow", 180.0),
            ("Right", "receptor-hudarrow", -90.0),
            ("UpLeft", "receptor-s_hudarrow", 0.0),
            ("UpRight", "receptor-s_hudarrow", 90.0),
        ];
        for (button, file, degrees) in cases {
            let tree = runtime
                .load_element(data.clone(), button, "Receptor", "4th")
                .unwrap_or_else(|error| panic!("{button} receptor: {error:#}"));
            assert_eq!(tree.sprites.len(), 1, "{button}");
            let arrow = &tree.sprites[0];
            assert!(
                arrow.texture.file_name().is_some_and(|name| {
                    name.to_string_lossy()
                        .to_ascii_lowercase()
                        .starts_with(file)
                }),
                "{button} loaded {}",
                arrow.texture.display()
            );
            assert_eq!(arrow.columns, 4, "{button} sheet");
            assert_eq!(arrow.anim_frames, 4, "{button} animation");
            let expected = degrees.to_radians();
            assert!(
                (arrow.rotation_radians - expected).abs() < 1e-4,
                "{button} rotation {} != {degrees}",
                arrow.rotation_radians.to_degrees()
            );
        }
    }

    fn standard_solo_freeze_tails_use_freezetail_cells() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        if !root.join("dance").join("standard-solo").is_dir() {
            return;
        }
        let manager = NoteSkinManager::new(root);
        let data = manager
            .load("dance", "standard-solo")
            .expect("standard-solo");
        let runtime = LuaRuntime::new(manager);
        for (button, frame) in [("Left", 0), ("Down", 1), ("Up", 2), ("Right", 3)] {
            let tree = runtime
                .load_element(data.clone(), button, "Hold Bottomcap Active", "4th")
                .unwrap_or_else(|error| panic!("{button} tail: {error:#}"));
            assert_eq!(tree.sprites.len(), 1, "{button}");
            let sprite = &tree.sprites[0];
            assert!(
                sprite
                    .texture
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("solo-freezetail.png")),
                "{button} loaded {}",
                sprite.texture.display()
            );
            assert_eq!(sprite.columns, 4, "{button} sheet");
            assert_eq!(sprite.base_frame, frame, "{button} cell");
            assert!(sprite.rotation_radians.abs() < 1e-5, "{button} rotation");
            assert_eq!(sprite.zoom, [1.0, 1.0], "{button} zoom");
        }
    }

    #[test]
    fn loads_representative_bundled_skin_taps() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        for (game, skin, button) in [
            ("dance", "Delta", "Left"),
            ("pump", "delta", "UpLeft"),
            ("kb7", "retrobar", "Key1"),
            ("popn", "default", "Right Yellow"),
            ("popn", "standard-popn", "Right Yellow"),
        ] {
            let manager = NoteSkinManager::new(root.clone());
            let data = manager.load(game, skin).expect("bundled skin");
            let runtime = LuaRuntime::new(manager);
            let tree = runtime
                .load_element(data, button, "Tap Note", "4th")
                .unwrap_or_else(|error| panic!("{game}/{skin}: {error:#}"));
            assert!(!tree.sprites.is_empty(), "{game}/{skin} tap is blank");
        }
    }

    #[test]
    fn dance_skins_load_receptor_explosions() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        for skin in [
            "default",
            "Delta",
            "cirx",
            "periwinkle-inf-flash",
            "standard-note",
            "standard-solo",
            "Wafles3-Fixed",
            "flashymatrasubtleholds",
            "Midare++",
            "USWOrbularSM5",
        ] {
            if !root.join("dance").join(skin).is_dir() {
                continue;
            }
            let manager = NoteSkinManager::new(root.clone());
            let data = manager
                .load("dance", skin)
                .unwrap_or_else(|error| panic!("{skin}: {error:#}"));
            let runtime = LuaRuntime::new(manager);
            let tree = runtime
                .load_element(data, "Down", "Explosion", "4th")
                .unwrap_or_else(|error| panic!("{skin} explosion: {error:#}"));
            let has = |name: &str| {
                tree.sprites
                    .iter()
                    .any(|sprite| sprite.commands.contains_key(name))
            };
            let hold_flash =
                skin.eq_ignore_ascii_case("default") || has("holdingon") || has("rollon");
            assert!(
                has("w1") && hold_flash,
                "{skin} explosion sprites: {:?}",
                tree.sprites
                    .iter()
                    .map(|sprite| {
                        (
                            sprite.element.clone(),
                            sprite
                                .texture
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned()),
                            sprite.commands.keys().cloned().collect::<Vec<_>>(),
                        )
                    })
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn cirx_tap_note_uses_underscore_doubleres_sheet() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        let bundled = fixture.join("dance/cirx/_down tap note 1x8 (doubleres).png");
        let external = std::env::var("DDREAM_NOTESKIN_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                PathBuf::from(
                    "/mnt/c/Users/leo137/AppData/Local/ddream-plus-target/release/NoteSkins",
                )
            });
        let sheet = if bundled.is_file() {
            bundled
        } else {
            external.join("dance/cirx/_down tap note 1x8 (doubleres).png")
        };
        if !sheet.is_file() {
            return;
        }
        let manager = if fixture.join("dance/cirx").is_dir() {
            NoteSkinManager::new(fixture)
        } else {
            NoteSkinManager::with_roots(vec![external, fixture])
        };
        let data = manager
            .load("dance", "cirx")
            .unwrap_or_else(|error| panic!("cirx: {error:#}"));
        let runtime = LuaRuntime::new(manager);
        let tree = runtime
            .load_element(data, "Down", "Tap Note", "4th")
            .expect("cirx tap note");
        assert_eq!(tree.sprites.len(), 1, "expected a single tap sprite");
        let name = tree.sprites[0]
            .texture
            .file_name()
            .expect("texture path")
            .to_string_lossy()
            .to_ascii_lowercase();
        assert!(
            name.contains("_down tap note"),
            "cirx tap fell back to the wrong texture: {name}"
        );
        assert_eq!((tree.sprites[0].columns, tree.sprites[0].rows), (1, 8));
    }

    #[test]
    fn cirx_tap_lift_uses_lift_png() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        let bundled = fixture.join("dance/cirx/lift.png");
        let external = std::env::var("DDREAM_NOTESKIN_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                PathBuf::from(
                    "/mnt/c/Users/leo137/AppData/Local/ddream-plus-target/release/NoteSkins",
                )
            });
        let lift = if bundled.is_file() {
            bundled
        } else {
            external.join("dance/cirx/lift.png")
        };
        if !lift.is_file() {
            return;
        }
        let manager = if fixture.join("dance/cirx").is_dir() {
            NoteSkinManager::new(fixture)
        } else {
            NoteSkinManager::with_roots(vec![external, fixture])
        };
        let data = manager
            .load("dance", "cirx")
            .unwrap_or_else(|error| panic!("cirx: {error:#}"));
        let runtime = LuaRuntime::new(manager);
        let tree = runtime
            .load_element(data, "Down", "Tap Lift", "4th")
            .expect("cirx tap lift");
        assert_eq!(tree.sprites.len(), 1);
        assert!(
            tree.sprites[0]
                .texture
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("lift.png")),
            "cirx lift fell back to the wrong texture: {}",
            tree.sprites[0].texture.display()
        );
        assert!(
            !tree.sprites[0]
                .texture
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("animlift.png")),
            "cirx should use its own lift art, not animlift"
        );
    }

    #[test]
    fn seizling_taps_use_its_colored_notes_not_the_default_circles() {
        let external = PathBuf::from(
            "/mnt/c/Users/leo137/AppData/Local/ddream-plus-target/release/NoteSkins",
        );
        if !external.join("dance/DJMax-Seizling/white tap note.lua").is_file() {
            return;
        }
        let manager = NoteSkinManager::new(external);
        let data = manager.load("dance", "DJMax-Seizling").unwrap();
        let runtime = LuaRuntime::new(manager);
        runtime.set_steps_type("dance-single", 4);
        let left = runtime
            .load_element(data.clone(), "Left", "Tap Note", "4th")
            .unwrap();
        let down = runtime
            .load_element(data, "Down", "Tap Note", "4th")
            .unwrap();
        let name = |tree: &DrawTree| {
            tree.sprites[0]
                .texture
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_ascii_lowercase()
        };
        assert!(name(&left).contains("white tap note"), "{}", name(&left));
        assert!(name(&down).contains("blue tap note"), "{}", name(&down));
        assert!(left.sprites[0].res_size.is_some());
        assert!(left.sprites[0].offset[1] < 0.0);
    }
}
