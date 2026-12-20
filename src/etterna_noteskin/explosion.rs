// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;

/// Visual state of one explosion sprite after playing a StepMania command.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExplosionPose {
    pub visible: bool,
    pub color: [f32; 4],
    pub zoom: f32,
    pub rotation_degrees: f32,
}

impl ExplosionPose {
    fn hidden() -> Self {
        Self {
            visible: false,
            color: [1.0, 1.0, 1.0, 0.0],
            zoom: 1.0,
            rotation_degrees: 0.0,
        }
    }
}

/// Dim ghost layers hide themselves on the Bright command. Playback here is a
/// perfect hit, which Etterna draws with the bright layer.
pub fn hidden_on_bright(commands: &BTreeMap<String, String>) -> bool {
    commands
        .get("bright")
        .is_some_and(|command| sets_visible(command, false))
}

/// Inlines `queuecommand,Name` / `playcommand,Name` with the actor's own
/// `NameCommand`, a few levels deep.
pub fn expand_queued_commands(commands: &BTreeMap<String, String>, script: &str) -> String {
    fn expand(commands: &BTreeMap<String, String>, script: &str, depth: usize) -> String {
        script
            .split(';')
            .map(|piece| {
                let mut args = piece.splitn(2, ',');
                let name = args.next().unwrap_or_default().trim().to_ascii_lowercase();
                let target = args
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .trim_matches(['\'', '"'])
                    .to_ascii_lowercase();
                if depth > 0 && (name == "queuecommand" || name == "playcommand") {
                    if let Some(next) = commands.get(&target) {
                        return expand(commands, next, depth - 1);
                    }
                }
                piece.to_owned()
            })
            .collect::<Vec<_>>()
            .join(";")
    }
    expand(commands, script, 4)
}

/// The InitCommand followed by `script`, both with queued commands inlined,
/// so a command starts from the state the InitCommand left behind.
pub fn native_command_script(commands: &BTreeMap<String, String>, script: &str) -> String {
    let init = commands
        .get("init")
        .map(|init| expand_queued_commands(commands, init))
        .unwrap_or_default();
    format!("{init};{}", expand_queued_commands(commands, script))
}

/// Layers whose InitCommand leaves them invisible (e.g. a press light at
/// `diffusealpha,0`) only show up after a gameplay command.
pub fn hidden_by_init(commands: &BTreeMap<String, String>) -> bool {
    commands
        .get("init")
        .filter(|command| !command.trim().is_empty())
        .is_some_and(|command| {
            let pose = pose_at(command, f32::MAX, 0.0);
            !pose.visible || pose.color[3] <= 0.0
        })
}

pub fn pose_at(command: &str, elapsed: f32, phase: f32) -> ExplosionPose {
    if command.trim().is_empty() {
        return ExplosionPose::hidden();
    }
    let mut state = State::baseline();
    let mut effects = Effects::default();
    let mut segments: Vec<Segment> = Vec::new();
    let mut open: Option<Segment> = None;

    for piece in split_top(command, ';') {
        let mut args = split_top(&piece, ',');
        if args.is_empty() {
            continue;
        }
        let name = args.remove(0).to_ascii_lowercase();
        match name.as_str() {
            "linear" | "decelerate" | "accelerate" | "sleep" => {
                if let Some(segment) = open.take() {
                    segments.push(segment);
                }
                let ease = match name.as_str() {
                    "decelerate" => Ease::Decelerate,
                    "accelerate" => Ease::Accelerate,
                    "sleep" => Ease::Sleep,
                    _ => Ease::Linear,
                };
                open = Some(Segment {
                    duration: args
                        .first()
                        .and_then(|value| parse_f32(value))
                        .unwrap_or(0.0),
                    ease,
                    targets: Targets::default(),
                });
            }
            "diffuse" => {
                if let Some(color) = parse_diffuse(&args) {
                    assign(&mut state, &mut open, |targets| targets.color = Some(color));
                }
            }
            "diffusealpha" => {
                if let Some(alpha) = args.first().and_then(|value| parse_f32(value)) {
                    assign(&mut state, &mut open, |targets| targets.alpha = Some(alpha));
                }
            }
            "zoom" | "zoomx" | "zoomy" => {
                if let Some(zoom) = args.first().and_then(|value| parse_f32(value)) {
                    assign(&mut state, &mut open, |targets| targets.zoom = Some(zoom));
                }
            }
            "rotationz" => {
                if let Some(rotation) = args.first().and_then(|value| parse_f32(value)) {
                    assign(&mut state, &mut open, |targets| {
                        targets.rotation = Some(rotation);
                    });
                }
            }
            "visible" => {
                state.visible = args.first().is_some_and(|value| is_true(value));
            }
            "glowshift" => effects.glow = true,
            "pulse" => effects.pulse = true,
            "stopeffect" => {
                effects.glow = false;
                effects.pulse = false;
            }
            "effectcolor1" => {
                if let Some(color) = args.first().and_then(|value| parse_color(value)) {
                    effects.glow_alpha[0] = color[3];
                }
            }
            "effectcolor2" => {
                if let Some(color) = args.first().and_then(|value| parse_color(value)) {
                    effects.glow_alpha[1] = color[3];
                }
            }
            "effectperiod" => {
                if let Some(period) = args.first().and_then(|value| parse_f32(value)) {
                    effects.period = period.max(0.001);
                }
            }
            "effectmagnitude" => {
                let magnitude = args
                    .iter()
                    .filter_map(|value| parse_f32(value))
                    .fold(1.0_f32, f32::max);
                effects.pulse_zoom = magnitude;
            }
            _ => {}
        }
    }
    if let Some(segment) = open.take() {
        segments.push(segment);
    }

    let mut time = 0.0_f32;
    for segment in &segments {
        let duration = segment.duration.max(0.0);
        let end = time + duration;
        if elapsed >= end || duration <= f32::EPSILON {
            apply_targets(&mut state, &segment.targets, 1.0);
            time = end;
            continue;
        }
        let mut amount = if duration <= f32::EPSILON {
            1.0
        } else {
            ((elapsed - time) / duration).clamp(0.0, 1.0)
        };
        amount = match segment.ease {
            Ease::Linear | Ease::Sleep => amount,
            Ease::Decelerate => 1.0 - (1.0 - amount).powi(2),
            Ease::Accelerate => amount * amount,
        };
        if segment.ease != Ease::Sleep {
            apply_targets(&mut state, &segment.targets, amount);
        }
        break;
    }

    if effects.glow || effects.pulse {
        let wave = ((phase / effects.period) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
        if effects.glow {
            let span = (effects.glow_alpha[1] - effects.glow_alpha[0])
                .abs()
                .clamp(0.0, 1.0);
            state.color[3] *= lerp(1.0 - span, 1.0, wave);
        }
        if effects.pulse {
            state.zoom *= lerp(1.0, effects.pulse_zoom.max(0.0), wave);
        }
    }

    state.visible = state.visible && state.color[3] > 0.01 && state.zoom > 0.01;
    ExplosionPose {
        visible: state.visible,
        color: state.color,
        zoom: state.zoom,
        rotation_degrees: state.rotation,
    }
}

fn sets_visible(command: &str, visible: bool) -> bool {
    split_top(command, ';').into_iter().any(|piece| {
        let args = split_top(&piece, ',');
        let Some(name) = args.first() else {
            return false;
        };
        if !name.eq_ignore_ascii_case("visible") {
            return false;
        }
        match args.get(1) {
            Some(value) if visible => is_true(value),
            Some(value) => is_false(value),
            None => false,
        }
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ease {
    Linear,
    Decelerate,
    Accelerate,
    Sleep,
}

#[derive(Clone, Copy, Default)]
struct Targets {
    color: Option<[f32; 4]>,
    alpha: Option<f32>,
    zoom: Option<f32>,
    rotation: Option<f32>,
}

struct Segment {
    duration: f32,
    ease: Ease,
    targets: Targets,
}

struct State {
    visible: bool,
    color: [f32; 4],
    zoom: f32,
    rotation: f32,
}

impl State {
    fn baseline() -> Self {
        Self {
            visible: true,
            color: [1.0, 1.0, 1.0, 1.0],
            zoom: 1.0,
            rotation: 0.0,
        }
    }
}

struct Effects {
    glow: bool,
    glow_alpha: [f32; 2],
    pulse: bool,
    pulse_zoom: f32,
    period: f32,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            glow: false,
            glow_alpha: [0.0, 0.0],
            pulse: false,
            pulse_zoom: 1.0,
            period: 1.0,
        }
    }
}

fn assign(state: &mut State, open: &mut Option<Segment>, set: impl FnOnce(&mut Targets)) {
    if let Some(segment) = open.as_mut() {
        set(&mut segment.targets);
        return;
    }
    let mut targets = Targets::default();
    set(&mut targets);
    apply_targets(state, &targets, 1.0);
}

fn apply_targets(state: &mut State, targets: &Targets, amount: f32) {
    if let Some(color) = targets.color {
        for (channel, target) in state.color.iter_mut().zip(color) {
            *channel = lerp(*channel, target, amount);
        }
    }
    if let Some(alpha) = targets.alpha {
        state.color[3] = lerp(state.color[3], alpha, amount);
    }
    if let Some(zoom) = targets.zoom {
        state.zoom = lerp(state.zoom, zoom, amount);
    }
    if let Some(rotation) = targets.rotation {
        state.rotation = lerp(state.rotation, rotation, amount);
    }
}

fn lerp(from: f32, to: f32, amount: f32) -> f32 {
    from + (to - from) * amount
}

fn is_true(value: &str) -> bool {
    let value = unquote(value);
    value.eq_ignore_ascii_case("true") || value == "1"
}

fn is_false(value: &str) -> bool {
    let value = unquote(value);
    value.eq_ignore_ascii_case("false") || value == "0"
}

fn parse_diffuse(args: &[String]) -> Option<[f32; 4]> {
    if args.len() == 1 {
        return parse_color(&args[0]);
    }
    let numbers: Vec<f32> = args.iter().filter_map(|value| parse_f32(value)).collect();
    match numbers.as_slice() {
        [r, g, b, a] => Some([*r, *g, *b, *a]),
        [r, g, b] => Some([*r, *g, *b, 1.0]),
        _ => None,
    }
}

fn parse_color(value: &str) -> Option<[f32; 4]> {
    let value = unquote(value);
    let inner = value
        .strip_prefix("color(")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(value);
    let inner = unquote(inner);
    if let Some(color) = parse_hex_color(inner) {
        return Some(color);
    }
    let numbers: Vec<f32> = inner
        .split(',')
        .filter_map(|part| part.trim().parse::<f32>().ok())
        .collect();
    match numbers.as_slice() {
        [r, g, b, a] => Some([*r, *g, *b, *a]),
        [r, g, b] => Some([*r, *g, *b, 1.0]),
        _ => None,
    }
}

fn parse_hex_color(value: &str) -> Option<[f32; 4]> {
    let hex = value.strip_prefix('#')?;
    let channel = |slice: &str| {
        u8::from_str_radix(slice, 16)
            .ok()
            .map(|byte| byte as f32 / 255.0)
    };
    match hex.len() {
        6 => Some([
            channel(&hex[0..2])?,
            channel(&hex[2..4])?,
            channel(&hex[4..6])?,
            1.0,
        ]),
        8 => Some([
            channel(&hex[0..2])?,
            channel(&hex[2..4])?,
            channel(&hex[4..6])?,
            channel(&hex[6..8])?,
        ]),
        _ => None,
    }
}

fn parse_f32(value: &str) -> Option<f32> {
    unquote(value).parse::<f32>().ok()
}

fn unquote(value: &str) -> &str {
    value.trim().trim_matches('"').trim_matches('\'').trim()
}

fn split_top(input: &str, separator: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut depth = 0_i32;
    for character in input.chars() {
        if let Some(mark) = quote {
            current.push(character);
            if character == mark {
                quote = None;
            }
            continue;
        }
        match character {
            '"' | '\'' => {
                quote = Some(character);
                current.push(character);
            }
            '(' => {
                depth += 1;
                current.push(character);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                current.push(character);
            }
            found if found == separator && depth == 0 => {
                let trimmed = current.trim();
                if !trimmed.is_empty() {
                    parts.push(trimmed.to_owned());
                }
                current.clear();
            }
            _ => current.push(character),
        }
    }
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        parts.push(trimmed.to_owned());
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_commands_are_inlined_after_the_init_state() {
        let commands = BTreeMap::from([
            ("init".to_owned(), "zoom,0.5;diffusealpha,0".to_owned()),
            ("w1".to_owned(), "queuecommand,Bomb".to_owned()),
            ("bomb".to_owned(), "diffusealpha,1;sleep,0.2;diffusealpha,0".to_owned()),
        ]);
        let script = native_command_script(&commands, &commands["w1"]);
        assert_eq!(script, "zoom,0.5;diffusealpha,0;diffusealpha,1;sleep,0.2;diffusealpha,0");
        let pose = pose_at(&script, 0.1, 0.0);
        assert_eq!(pose.color[3], 1.0);
        assert_eq!(pose.zoom, 0.5);
    }

    #[test]
    fn marvelous_tap_burst_fades_out() {
        let command =
            "diffuse,1.0,1.0,1.0,1;zoom,1;linear,0.06;zoom,1.1;linear,0.06;diffusealpha,0";
        let start = pose_at(command, 0.0, 0.0);
        assert!(start.visible);
        assert!((start.zoom - 1.0).abs() < 1e-4);
        assert!((start.color[3] - 1.0).abs() < 1e-4);
        let peaked = pose_at(command, 0.06, 0.0);
        assert!((peaked.zoom - 1.1).abs() < 1e-3);
        assert!((peaked.color[3] - 1.0).abs() < 1e-3);
        let gone = pose_at(command, 0.12, 0.0);
        assert!(!gone.visible);
    }

    #[test]
    fn delta_tap_holds_then_decelerates() {
        let command = "diffuse,1.0,1.0,1.0,1;sleep,0.1;decelerate,0.4;diffusealpha,0";
        assert!(pose_at(command, 0.1, 0.0).visible);
        let midway = pose_at(command, 0.3, 0.0);
        assert!(midway.visible);
        assert!(midway.color[3] < 0.5);
        assert!(!pose_at(command, 0.5, 0.0).visible);
    }

    #[test]
    fn hold_commands_toggle_visibility_and_glow() {
        assert!(pose_at("visible,true", 0.0, 0.0).visible);
        assert!(!pose_at("diffusealpha,0", 0.0, 0.0).visible);
        let glowing = pose_at(
            r#"diffusealpha,1;glowshift;effectcolor1,color("1,1,1,0");effectcolor2,color("1,1,1,0.7");effectperiod,0.1"#,
            0.0,
            0.0,
        );
        assert!(glowing.visible);
        assert!(glowing.color[3] < 1.0);
        let pulsing = pose_at(
            "blend,'BlendMode_Add';pulse;effectmagnitude,1,1.125,1;effectperiod,0.05;visible,true",
            0.0,
            0.0125,
        );
        assert!(pulsing.visible);
        assert!(pulsing.zoom > 1.0);
    }

    #[test]
    fn hex_diffuse_tints_the_sprite() {
        let pose = pose_at("diffuse,#ff0000;zoomx,0.5", 0.0, 0.0);
        assert!((pose.color[0] - 1.0).abs() < 1e-4);
        assert!(pose.color[1] < 1e-4);
        assert!(pose.color[2] < 1e-4);
        let yellow = pose_at("diffuse,1.000000,1.000000,0.000000,1", 0.0, 0.0);
        assert!((yellow.color[0] - 1.0).abs() < 1e-4);
        assert!((yellow.color[1] - 1.0).abs() < 1e-4);
        assert!(yellow.color[2] < 1e-4);
    }

    #[test]
    fn bright_command_hides_the_dim_layer() {
        let mut commands = BTreeMap::new();
        commands.insert("bright".to_owned(), "visible,false".to_owned());
        commands.insert("dim".to_owned(), "visible,true".to_owned());
        assert!(hidden_on_bright(&commands));
        commands.insert("bright".to_owned(), "visible,true".to_owned());
        assert!(!hidden_on_bright(&commands));
    }
}
