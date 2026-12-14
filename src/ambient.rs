// SPDX-License-Identifier: GPL-3.0-or-later

//! Optional overlays drawn on the song background. One effect is active at a time.

use std::f32::consts::{PI, TAU};

use eframe::egui::{
    epaint::Mesh, Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbientEffect {
    #[default]
    None,
    Snow,
    CherryBlossoms,
    AutumnLeaves,
    Fireflies,
    Rain,
    Bubbles,
    DandelionSeeds,
    FallingFlowerPetals,
    Pollen,
    Clouds,
    MagicDust,
    AuroraBorealis,
    Starfield,
    FloatingStars,
    MeteorShower,
    Galaxy,
    BlackHole,
    GlowingParticles,
    AmbientLightPulses,
    FloatingGoldenDust,
    Confetti,
    DvdLogo,
    Aquarium,
    KoiPond,
    MatrixRain,
    Glitch,
    Lightning,
    FireAndEmbers,
    Heartbeat,
    ShootingStars,
    WaterRipples,
    Underwater,
    NeonParticles,
    CrtScanlines,
    ChromaticAberration,
    FloatingLanterns,
    SoapBubbles,
    ElectricSparks,
    FloatingFeathers,
    Fireworks,
    Tornado,
    Sandstorm,
    Fog,
    Rainbow,
    HolographicShimmer,
    PixelParticles,
    Snowstorm,
    FallingCoins,
    FloatingMusicNotes,
    MagicalSpellCircles,
    MoonGlow,
    SunRays,
    DriftingMist,
    BokehLights,
    LightLeaks,
    DustMotes,
    CandleFlicker,
    OceanCaustics,
    PolarHaze,
    TwinklingNightSky,
    SlowComet,
    NebulaClouds,
    GlowingThreads,
    BreathingVignette,
    FallingAsh,
    SlowRisingEmbers,
    RainOnGlass,
    FloatingLightOrbs,
    TideGlow,
    PrismDrift,
}

pub struct AmbientGroup {
    pub title: &'static str,
    pub effects: &'static [AmbientEffect],
}

impl AmbientEffect {
    pub const WEATHER: &'static [Self] = &[
        Self::Snow,
        Self::CherryBlossoms,
        Self::AutumnLeaves,
        Self::Fireflies,
        Self::Rain,
        Self::Bubbles,
        Self::DandelionSeeds,
        Self::FallingFlowerPetals,
        Self::Pollen,
        Self::Clouds,
    ];
    pub const AMBIENT: &'static [Self] = &[
        Self::MagicDust,
        Self::AuroraBorealis,
        Self::Starfield,
        Self::FloatingStars,
        Self::MeteorShower,
        Self::Galaxy,
        Self::BlackHole,
        Self::GlowingParticles,
        Self::AmbientLightPulses,
        Self::FloatingGoldenDust,
        Self::MoonGlow,
        Self::SunRays,
        Self::DriftingMist,
        Self::BokehLights,
        Self::LightLeaks,
        Self::DustMotes,
        Self::CandleFlicker,
        Self::OceanCaustics,
        Self::PolarHaze,
        Self::TwinklingNightSky,
        Self::SlowComet,
        Self::NebulaClouds,
        Self::GlowingThreads,
        Self::BreathingVignette,
        Self::FallingAsh,
        Self::SlowRisingEmbers,
        Self::RainOnGlass,
        Self::FloatingLightOrbs,
        Self::TideGlow,
        Self::PrismDrift,
    ];
    pub const FUN: &'static [Self] = &[
        Self::Confetti,
        Self::DvdLogo,
        Self::Aquarium,
        Self::KoiPond,
        Self::MatrixRain,
        Self::Glitch,
        Self::Lightning,
        Self::FireAndEmbers,
        Self::Heartbeat,
        Self::ShootingStars,
    ];
    pub const OTHER: &'static [Self] = &[
        Self::WaterRipples,
        Self::Underwater,
        Self::NeonParticles,
        Self::CrtScanlines,
        Self::ChromaticAberration,
        Self::FloatingLanterns,
        Self::SoapBubbles,
        Self::ElectricSparks,
        Self::FloatingFeathers,
        Self::Fireworks,
        Self::Tornado,
        Self::Sandstorm,
        Self::Fog,
        Self::Rainbow,
        Self::HolographicShimmer,
        Self::PixelParticles,
        Self::Snowstorm,
        Self::FallingCoins,
        Self::FloatingMusicNotes,
        Self::MagicalSpellCircles,
    ];

    pub const GROUPS: &'static [AmbientGroup] = &[
        AmbientGroup {
            title: "Weather & Nature",
            effects: Self::WEATHER,
        },
        AmbientGroup {
            title: "Ambient & Atmospheric",
            effects: Self::AMBIENT,
        },
        AmbientGroup {
            title: "Fun & Interactive",
            effects: Self::FUN,
        },
        AmbientGroup {
            title: "Other Visual Effects",
            effects: Self::OTHER,
        },
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Snow => "Snow",
            Self::CherryBlossoms => "Cherry blossoms",
            Self::AutumnLeaves => "Autumn leaves",
            Self::Fireflies => "Fireflies",
            Self::Rain => "Rain",
            Self::Bubbles => "Bubbles",
            Self::DandelionSeeds => "Dandelion seeds",
            Self::FallingFlowerPetals => "Falling flower petals",
            Self::Pollen => "Pollen",
            Self::Clouds => "Clouds",
            Self::MagicDust => "Magic dust",
            Self::AuroraBorealis => "Aurora borealis",
            Self::Starfield => "Starfield",
            Self::FloatingStars => "Floating stars",
            Self::MeteorShower => "Meteor shower",
            Self::Galaxy => "Galaxy",
            Self::BlackHole => "Black hole",
            Self::GlowingParticles => "Glowing particles",
            Self::AmbientLightPulses => "Ambient light pulses",
            Self::FloatingGoldenDust => "Floating golden dust",
            Self::Confetti => "Confetti",
            Self::DvdLogo => "DVD bouncing logo",
            Self::Aquarium => "Aquarium",
            Self::KoiPond => "Koi pond",
            Self::MatrixRain => "Matrix rain",
            Self::Glitch => "Glitch",
            Self::Lightning => "Lightning",
            Self::FireAndEmbers => "Fire and embers",
            Self::Heartbeat => "Heartbeat",
            Self::ShootingStars => "Shooting stars",
            Self::WaterRipples => "Water ripples",
            Self::Underwater => "Underwater",
            Self::NeonParticles => "Neon particles",
            Self::CrtScanlines => "Retro CRT scanlines",
            Self::ChromaticAberration => "Chromatic aberration",
            Self::FloatingLanterns => "Floating lanterns",
            Self::SoapBubbles => "Soap bubbles",
            Self::ElectricSparks => "Electric sparks",
            Self::FloatingFeathers => "Floating feathers",
            Self::Fireworks => "Fireworks",
            Self::Tornado => "Tornado",
            Self::Sandstorm => "Sandstorm",
            Self::Fog => "Fog",
            Self::Rainbow => "Rainbow",
            Self::HolographicShimmer => "Holographic shimmer",
            Self::PixelParticles => "Pixel particles",
            Self::Snowstorm => "Snowstorm",
            Self::FallingCoins => "Falling coins",
            Self::FloatingMusicNotes => "Floating music notes",
            Self::MagicalSpellCircles => "Magical spell circles",
            Self::MoonGlow => "Moon glow",
            Self::SunRays => "Sun rays",
            Self::DriftingMist => "Drifting mist",
            Self::BokehLights => "Bokeh lights",
            Self::LightLeaks => "Light leaks",
            Self::DustMotes => "Dust motes",
            Self::CandleFlicker => "Candle flicker",
            Self::OceanCaustics => "Ocean caustics",
            Self::PolarHaze => "Polar haze",
            Self::TwinklingNightSky => "Twinkling night sky",
            Self::SlowComet => "Slow comet",
            Self::NebulaClouds => "Nebula clouds",
            Self::GlowingThreads => "Glowing threads",
            Self::BreathingVignette => "Breathing vignette",
            Self::FallingAsh => "Falling ash",
            Self::SlowRisingEmbers => "Slow rising embers",
            Self::RainOnGlass => "Rain on glass",
            Self::FloatingLightOrbs => "Floating light orbs",
            Self::TideGlow => "Tide glow",
            Self::PrismDrift => "Prism drift",
        }
    }
}

/// Snow is drawn by the editor itself, so it is skipped here.
pub fn paint(painter: &Painter, rect: Rect, effect: AmbientEffect, time: f32, opacity: u8) {
    if matches!(effect, AmbientEffect::None | AmbientEffect::Snow)
        || opacity == 0
        || rect.width() < 2.0
        || rect.height() < 2.0
    {
        return;
    }
    let fx = Fx {
        p: painter.with_clip_rect(rect),
        r: rect,
        t: time,
        k: f32::from(opacity.min(100)) / 100.0,
    };
    let fx = &fx;
    match effect {
        AmbientEffect::None | AmbientEffect::Snow => {}
        AmbientEffect::CherryBlossoms => petals(
            fx,
            &[rgb(255, 183, 205), rgb(255, 205, 220), rgb(250, 160, 190), rgb(255, 228, 236)],
            46.0,
            (5.0, 9.0),
            false,
        ),
        AmbientEffect::AutumnLeaves => leaves(fx),
        AmbientEffect::Fireflies => fireflies(fx),
        AmbientEffect::Rain => rain(fx),
        AmbientEffect::Bubbles => bubbles(fx),
        AmbientEffect::DandelionSeeds => dandelion(fx),
        AmbientEffect::FallingFlowerPetals => petals(
            fx,
            &[
                rgb(255, 250, 250),
                rgb(210, 180, 255),
                rgb(255, 200, 160),
                rgb(255, 236, 150),
                rgb(255, 170, 200),
            ],
            36.0,
            (6.0, 11.0),
            true,
        ),
        AmbientEffect::Pollen => pollen(fx),
        AmbientEffect::Clouds => clouds(fx),
        AmbientEffect::MagicDust => magic_dust(fx),
        AmbientEffect::AuroraBorealis => aurora(fx),
        AmbientEffect::Starfield => starfield(fx),
        AmbientEffect::FloatingStars => floating_stars(fx),
        AmbientEffect::MeteorShower => meteors(fx, true),
        AmbientEffect::Galaxy => galaxy(fx),
        AmbientEffect::BlackHole => black_hole(fx),
        AmbientEffect::GlowingParticles => glowing_particles(fx),
        AmbientEffect::AmbientLightPulses => pulses(fx),
        AmbientEffect::FloatingGoldenDust => golden_dust(fx),
        AmbientEffect::Confetti => confetti(fx),
        AmbientEffect::DvdLogo => dvd_logo(fx),
        AmbientEffect::Aquarium => aquarium(fx),
        AmbientEffect::KoiPond => koi_pond(fx),
        AmbientEffect::MatrixRain => matrix(fx),
        AmbientEffect::Glitch => glitch(fx),
        AmbientEffect::Lightning => lightning(fx),
        AmbientEffect::FireAndEmbers => fire(fx),
        AmbientEffect::Heartbeat => heartbeat(fx),
        AmbientEffect::ShootingStars => meteors(fx, false),
        AmbientEffect::WaterRipples => ripples(fx),
        AmbientEffect::Underwater => underwater(fx),
        AmbientEffect::NeonParticles => neon(fx),
        AmbientEffect::CrtScanlines => scanlines(fx),
        AmbientEffect::ChromaticAberration => aberration(fx),
        AmbientEffect::FloatingLanterns => lanterns(fx),
        AmbientEffect::SoapBubbles => soap_bubbles(fx),
        AmbientEffect::ElectricSparks => sparks(fx),
        AmbientEffect::FloatingFeathers => feathers(fx),
        AmbientEffect::Fireworks => fireworks(fx),
        AmbientEffect::Tornado => tornado(fx),
        AmbientEffect::Sandstorm => sandstorm(fx),
        AmbientEffect::Fog => fog(fx),
        AmbientEffect::Rainbow => rainbow(fx),
        AmbientEffect::HolographicShimmer => shimmer(fx),
        AmbientEffect::PixelParticles => pixels(fx),
        AmbientEffect::Snowstorm => snowstorm(fx),
        AmbientEffect::FallingCoins => coins(fx),
        AmbientEffect::FloatingMusicNotes => notes(fx),
        AmbientEffect::MagicalSpellCircles => spells(fx),
        AmbientEffect::MoonGlow => moon_glow(fx),
        AmbientEffect::SunRays => sun_rays(fx),
        AmbientEffect::DriftingMist => drifting_mist(fx),
        AmbientEffect::BokehLights => bokeh_lights(fx),
        AmbientEffect::LightLeaks => light_leaks(fx),
        AmbientEffect::DustMotes => dust_motes(fx),
        AmbientEffect::CandleFlicker => candle_flicker(fx),
        AmbientEffect::OceanCaustics => ocean_caustics(fx),
        AmbientEffect::PolarHaze => polar_haze(fx),
        AmbientEffect::TwinklingNightSky => twinkling_night_sky(fx),
        AmbientEffect::SlowComet => slow_comet(fx),
        AmbientEffect::NebulaClouds => nebula_clouds(fx),
        AmbientEffect::GlowingThreads => glowing_threads(fx),
        AmbientEffect::BreathingVignette => breathing_vignette(fx),
        AmbientEffect::FallingAsh => falling_ash(fx),
        AmbientEffect::SlowRisingEmbers => slow_rising_embers(fx),
        AmbientEffect::RainOnGlass => rain_on_glass(fx),
        AmbientEffect::FloatingLightOrbs => floating_light_orbs(fx),
        AmbientEffect::TideGlow => tide_glow(fx),
        AmbientEffect::PrismDrift => prism_drift(fx),
    }
}

const CLEAR: Color32 = Color32::TRANSPARENT;

struct Fx {
    p: Painter,
    r: Rect,
    t: f32,
    k: f32,
}

impl Fx {
    fn w(&self) -> f32 {
        self.r.width()
    }

    fn h(&self) -> f32 {
        self.r.height()
    }

    fn min_side(&self) -> f32 {
        self.w().min(self.h())
    }

    fn count(&self, base: f32) -> u32 {
        let area = (self.r.area() / (1280.0 * 720.0)).sqrt().clamp(0.35, 2.0);
        ((base * area) as u32).max(1)
    }

    /// Additive color: brightens whatever is behind it.
    fn add(&self, c: Color32, a: f32) -> Color32 {
        let s = (a * self.k).clamp(0.0, 1.0);
        Color32::from_rgba_premultiplied(
            (f32::from(c.r()) * s) as u8,
            (f32::from(c.g()) * s) as u8,
            (f32::from(c.b()) * s) as u8,
            0,
        )
    }

    fn col(&self, c: Color32, a: f32) -> Color32 {
        let alpha = ((a * self.k).clamp(0.0, 1.0) * 255.0) as u8;
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
    }

    fn at(&self, x: f32, y: f32) -> Pos2 {
        Pos2::new(self.r.left() + x * self.w(), self.r.top() + y * self.h())
    }

    /// A particle moving at a steady velocity that wraps around the rect.
    fn drift(&self, i: u32, v: Vec2, sway: f32, margin: f32) -> Pos2 {
        let speed = 0.6 + 0.8 * unit(i, 11);
        let w = self.w() + margin * 2.0;
        let h = self.h() + margin * 2.0;
        let x = (unit(i, 12) * w + self.t * v.x * speed).rem_euclid(w);
        let y = (unit(i, 13) * h + self.t * v.y * speed).rem_euclid(h);
        let s = (self.t * (0.4 + unit(i, 15) * 0.8) + unit(i, 14) * TAU).sin() * sway;
        let (sx, sy) = if v.y.abs() >= v.x.abs() { (s, 0.0) } else { (0.0, s) };
        Pos2::new(
            self.r.left() - margin + x + sx,
            self.r.top() - margin + y + sy,
        )
    }

    /// A particle that meanders around a fixed home position.
    fn wander(&self, i: u32, speed: f32) -> Pos2 {
        let a = self.t * speed;
        let x = unit(i, 21)
            + 0.13 * (a * (0.6 + unit(i, 22)) + unit(i, 23) * TAU).sin()
            + 0.05 * (a * (1.3 + unit(i, 24)) + unit(i, 25) * TAU).sin();
        let y = unit(i, 26)
            + 0.13 * (a * (0.6 + unit(i, 27)) + unit(i, 28) * TAU).cos()
            + 0.05 * (a * (1.4 + unit(i, 29)) + unit(i, 30) * TAU).cos();
        self.at(x, y)
    }

    /// Which repetition of a periodic event is running, and how far along it is.
    fn cycle(&self, i: u32, period: f32) -> (u32, f32) {
        let v = (self.t / period + unit(i, 40)).max(0.0);
        (v.floor() as u32, v.fract())
    }

    fn twinkle(&self, i: u32, rate: f32) -> f32 {
        (self.t * rate * (0.6 + unit(i, 41)) + unit(i, 42) * TAU).sin() * 0.5 + 0.5
    }

    fn mesh(&self, m: Mesh) {
        if !m.indices.is_empty() {
            self.p.add(Shape::mesh(m));
        }
    }

    fn radial(&self, c: Pos2, rx: f32, ry: f32, stops: &[(f32, Color32)]) {
        if rx < 0.5 || ry < 0.5 || stops.len() < 2 {
            return;
        }
        let n = ((rx.max(ry) * 0.5) as u32).clamp(10, 40);
        let rings = (stops.len() - 1) as u32;
        let mut m = Mesh::default();
        m.colored_vertex(c, stops[0].1);
        for s in 0..n {
            let a = s as f32 / n as f32 * TAU;
            let d = Vec2::new(a.cos() * rx, a.sin() * ry);
            for &(f, color) in &stops[1..] {
                m.colored_vertex(c + d * f, color);
            }
        }
        for s in 0..n {
            let a = 1 + s * rings;
            let b = 1 + ((s + 1) % n) * rings;
            m.add_triangle(0, a, b);
            for k in 0..rings - 1 {
                m.add_triangle(a + k, a + k + 1, b + k);
                m.add_triangle(a + k + 1, b + k + 1, b + k);
            }
        }
        self.mesh(m);
    }

    fn glow(&self, c: Pos2, r: f32, color: Color32, a: f32) {
        if a <= 0.004 {
            return;
        }
        self.radial(
            c,
            r,
            r,
            &[
                (0.0, self.add(color, a)),
                (0.3, self.add(color, a * 0.3)),
                (1.0, CLEAR),
            ],
        );
    }

    /// Soft blob with normal blending, for haze, smoke and clouds.
    fn blob(&self, c: Pos2, rx: f32, ry: f32, color: Color32) {
        self.radial(c, rx, ry, &[(0.0, color), (0.5, scale(color, 0.55)), (1.0, CLEAR)]);
    }

    fn soft_ring(
        &self,
        c: Pos2,
        r: f32,
        w: f32,
        squash: f32,
        start: f32,
        sweep: f32,
        color: impl Fn(f32) -> Color32,
    ) {
        if r <= 0.0 {
            return;
        }
        let n = ((r * sweep.abs() * 0.15) as u32).clamp(16, 96);
        let mut m = Mesh::default();
        for s in 0..=n {
            let f = s as f32 / n as f32;
            let a = start + sweep * f;
            let d = Vec2::new(a.cos(), a.sin() * squash);
            let inner = (r - w * 0.5).max(0.0);
            m.colored_vertex(c + d * inner, CLEAR);
            m.colored_vertex(c + d * r, color(f));
            m.colored_vertex(c + d * (r + w * 0.5), CLEAR);
        }
        for s in 0..n {
            let i = s * 3;
            let j = i + 3;
            m.add_triangle(i, i + 1, j);
            m.add_triangle(i + 1, j + 1, j);
            m.add_triangle(i + 1, i + 2, j + 1);
            m.add_triangle(i + 2, j + 2, j + 1);
        }
        self.mesh(m);
    }

    /// A tapered streak that fades from `head` to `tail`.
    fn streak(&self, head: Pos2, tail: Pos2, width: f32, color: Color32) {
        let d = head - tail;
        let len = d.length();
        if len < 0.5 {
            return;
        }
        let along = d / len;
        let n = Vec2::new(-along.y, along.x) * width * 0.5;
        let mut m = Mesh::default();
        m.colored_vertex(head + n, color);
        m.colored_vertex(head - n, color);
        m.colored_vertex(tail, CLEAR);
        m.colored_vertex(head + along * width * 0.5, color);
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 1, 3);
        self.mesh(m);
    }

    fn quad(&self, p: [Pos2; 4], c: [Color32; 4]) {
        let mut m = Mesh::default();
        for (pos, color) in p.into_iter().zip(c) {
            m.colored_vertex(pos, color);
        }
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 2, 3);
        self.mesh(m);
    }

    fn vgrad(&self, r: Rect, top: Color32, bottom: Color32) {
        self.quad(
            [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()],
            [top, top, bottom, bottom],
        );
    }

    fn hgrad(&self, r: Rect, left: Color32, right: Color32) {
        self.quad(
            [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()],
            [left, right, right, left],
        );
    }

    fn vignette(&self, color: Color32) {
        self.radial(
            self.r.center(),
            self.w() * 0.75,
            self.h() * 0.75,
            &[(0.0, CLEAR), (0.55, CLEAR), (1.0, color)],
        );
    }

    /// Fills a shape that is star-shaped around `center`.
    fn fan(&self, center: Pos2, pts: &[Pos2], inner: Color32, outer: Color32) {
        if pts.len() < 3 {
            return;
        }
        let n = pts.len() as u32;
        let mut m = Mesh::default();
        m.colored_vertex(center, inner);
        for &p in pts {
            m.colored_vertex(p, outer);
        }
        for s in 0..n {
            m.add_triangle(0, 1 + s, 1 + (s + 1) % n);
        }
        self.mesh(m);
    }

    fn sparkle(&self, c: Pos2, r: f32, color: Color32, a: f32, angle: f32) {
        if a <= 0.004 {
            return;
        }
        let pts = star_pts(c, r, r * 0.16, 4, angle);
        self.fan(c, &pts, self.add(Color32::WHITE, a), self.add(color, a * 0.6));
        self.glow(c, r * 1.3, color, a * 0.45);
    }

    fn glow_line(&self, pts: &[Pos2], width: f32, color: Color32, a: f32) {
        if pts.len() < 2 || a <= 0.004 {
            return;
        }
        self.p.add(Shape::line(pts.to_vec(), Stroke::new(width * 7.0, self.add(color, a * 0.08))));
        self.p.add(Shape::line(pts.to_vec(), Stroke::new(width * 2.8, self.add(color, a * 0.3))));
        self.p.add(Shape::line(
            pts.to_vec(),
            Stroke::new(width, self.add(mix(color, Color32::WHITE, 0.7), a)),
        ));
    }

    fn backdrop_stars(&self, base: f32) {
        for i in 0..self.count(base) {
            let p = self.at(unit(i + 9000, 1), unit(i + 9000, 2));
            let tw = 0.35 + 0.65 * self.twinkle(i + 9000, 1.5);
            let r = 0.5 + unit(i + 9000, 3).powi(3) * 1.4;
            self.p.circle_filled(p, r, self.add(rgb(220, 230, 255), 0.75 * tw));
            if r > 1.3 {
                self.glow(p, r * 5.0, rgb(180, 200, 255), 0.25 * tw);
            }
        }
    }
}

fn petals(fx: &Fx, palette: &[Color32], base: f32, size: (f32, f32), flowers: bool) {
    for i in 0..fx.count(base) {
        let depth = 0.45 + 0.55 * unit(i, 1);
        let s = (size.0 + unit(i, 2) * (size.1 - size.0)) * depth;
        let p = fx.drift(i, Vec2::new(22.0, 38.0) * depth, 28.0, 30.0);
        let dir = if unit(i, 3) > 0.5 { 1.0 } else { -1.0 };
        let spin = fx.t * (0.5 + unit(i, 4) * 1.3) * dir + unit(i, 5) * TAU;
        let flip = (fx.t * (0.9 + unit(i, 6) * 1.5) + unit(i, 7) * TAU).cos();
        let color = pick(palette, i);
        let a = 0.5 + 0.45 * depth;
        if flowers && unit(i, 8) > 0.72 {
            for petal in 0..5 {
                let angle = spin + petal as f32 / 5.0 * TAU;
                let center = p + rot(Vec2::new(s * 0.7, 0.0), angle);
                let pts = ellipse(center, s * 0.62, s * 0.4, angle, 12);
                fx.fan(
                    center,
                    &pts,
                    fx.col(mix(color, Color32::WHITE, 0.5), a),
                    fx.col(color, a),
                );
            }
            fx.p.circle_filled(p, s * 0.3, fx.col(rgb(255, 205, 80), a));
            continue;
        }
        let squash = flip.abs().max(0.18);
        let shade = if flip > 0.0 {
            mix(color, Color32::WHITE, 0.3)
        } else {
            mix(color, rgb(150, 70, 100), 0.2)
        };
        let pts: Vec<Pos2> = (0..18)
            .map(|j| {
                let th = j as f32 / 18.0 * TAU;
                let notch = 1.0 - 0.22 * th.cos().max(0.0).powi(30);
                let v = Vec2::new(
                    th.cos() * s * notch,
                    th.sin() * s * 0.6 * (1.0 + 0.3 * th.cos()) * squash,
                );
                p + rot(v, spin)
            })
            .collect();
        fx.fan(
            p + rot(Vec2::new(s * 0.2, 0.0), spin),
            &pts,
            fx.col(mix(shade, Color32::WHITE, 0.4), a),
            fx.col(shade, a),
        );
    }
}

fn leaves(fx: &Fx) {
    let palette = [
        rgb(230, 120, 40),
        rgb(200, 60, 30),
        rgb(240, 180, 50),
        rgb(165, 85, 35),
        rgb(215, 95, 35),
    ];
    for i in 0..fx.count(28.0) {
        let depth = 0.45 + 0.55 * unit(i, 1);
        let s = (8.0 + 8.0 * unit(i, 2)) * depth;
        let p = fx.drift(i, Vec2::new(30.0, 46.0) * depth, 40.0, 40.0);
        let dir = if unit(i, 3) > 0.5 { 1.0 } else { -1.0 };
        let spin = fx.t * (0.4 + unit(i, 4)) * dir + unit(i, 5) * TAU;
        let flip = (fx.t * (0.8 + unit(i, 6) * 1.2) + unit(i, 7) * TAU).cos();
        let squash = flip.abs().max(0.15);
        let color = pick(&palette, i);
        let shade = if flip > 0.0 { color } else { scale_rgb(color, 0.75) };
        let a = 0.55 + 0.4 * depth;
        let pts: Vec<Pos2> = (0..20)
            .map(|j| {
                let th = j as f32 / 20.0 * TAU;
                let sn = th.sin();
                p + rot(Vec2::new(th.cos() * s, sn * sn.abs() * s * 0.5 * squash), spin)
            })
            .collect();
        fx.fan(
            p,
            &pts,
            fx.col(mix(shade, rgb(255, 220, 120), 0.35), a),
            fx.col(shade, a),
        );
        let back = p + rot(Vec2::new(-s, 0.0), spin);
        fx.p.line_segment(
            [back, p + rot(Vec2::new(s * 0.9, 0.0), spin)],
            Stroke::new(1.0_f32, fx.col(scale_rgb(color, 0.5), a * 0.8)),
        );
        fx.p.line_segment(
            [back, p + rot(Vec2::new(-s * 1.35, s * 0.08 * squash), spin)],
            Stroke::new(1.2_f32, fx.col(rgb(110, 60, 25), a)),
        );
    }
}

fn fireflies(fx: &Fx) {
    for i in 0..fx.count(34.0) {
        let p = fx.wander(i, 0.25);
        let blink = fx.twinkle(i, 1.2).powi(2);
        let c = mix(rgb(200, 255, 120), rgb(255, 225, 110), unit(i, 3));
        fx.glow(p, 16.0 + 10.0 * unit(i, 4), c, 0.5 * blink);
        fx.glow(p, 4.0, rgb(255, 255, 220), 0.95 * blink);
    }
}

fn rain(fx: &Fx) {
    fx.vgrad(fx.r, fx.col(rgb(20, 30, 60), 0.18), fx.col(rgb(20, 30, 60), 0.05));
    for i in 0..fx.count(170.0) {
        let depth = unit(i, 1);
        let v = Vec2::new(70.0, 900.0) * (0.5 + depth);
        let p = fx.drift(i, v, 0.0, 60.0);
        let len = 12.0 + 30.0 * depth;
        fx.streak(
            p,
            p - v.normalized() * len,
            0.8 + 1.2 * depth,
            fx.add(rgb(175, 205, 255), 0.25 + 0.45 * depth),
        );
    }
    for i in 0..fx.count(20.0) {
        let (k, f) = fx.cycle(i, 0.7 + 0.4 * unit(i, 1));
        let s = seed(i, k);
        let c = Pos2::new(
            fx.r.left() + unit(s, 1) * fx.w(),
            fx.r.top() + (0.6 + 0.4 * unit(s, 2)) * fx.h(),
        );
        let a = (1.0 - f).powi(2) * 0.5;
        fx.soft_ring(c, 3.0 + 16.0 * f, 3.0, 0.3, 0.0, TAU, |_| fx.add(rgb(190, 215, 255), a));
    }
}

fn bubble(fx: &Fx, p: Pos2, r: f32, a: f32) {
    fx.radial(
        p,
        r,
        r,
        &[(0.0, CLEAR), (0.7, fx.add(rgb(140, 210, 255), 0.04 * a)), (1.0, fx.add(rgb(170, 225, 255), 0.3 * a))],
    );
    fx.p.circle_stroke(p, r, Stroke::new(1.0_f32, fx.add(rgb(210, 240, 255), 0.5 * a)));
    fx.glow(p + Vec2::new(-0.38, -0.4) * r, r * 0.45, Color32::WHITE, 0.6 * a);
    fx.p.circle_filled(p + Vec2::new(0.42, 0.45) * r, r * 0.08, fx.add(Color32::WHITE, 0.5 * a));
}

fn bubbles(fx: &Fx) {
    for i in 0..fx.count(30.0) {
        let r = 4.0 + 13.0 * unit(i, 1).powi(2);
        let p = fx.drift(i, Vec2::new(0.0, -30.0 - 30.0 * unit(i, 2)), 12.0, 30.0);
        bubble(fx, p, r, 0.9);
    }
}

fn dandelion(fx: &Fx) {
    for i in 0..fx.count(18.0) {
        let depth = 0.5 + 0.5 * unit(i, 1);
        let p = fx.drift(i, Vec2::new(28.0, -12.0) * depth, 30.0, 40.0);
        let tilt = (fx.t * 0.8 + unit(i, 2) * TAU).sin() * 0.35;
        let s = 11.0 * depth;
        let a = 0.5 + 0.5 * depth;
        let tip = p + rot(Vec2::new(0.0, s * 1.4), tilt);
        fx.glow(p, s * 1.6, Color32::WHITE, 0.12 * a);
        fx.p.line_segment([p, tip], Stroke::new(0.8_f32, fx.col(rgb(235, 235, 225), 0.7 * a)));
        fx.p.circle_filled(tip, 1.6 * depth, fx.col(rgb(150, 115, 70), 0.9 * a));
        for j in 0..15 {
            let angle = -PI / 2.0 + tilt + (j as f32 / 14.0 - 0.5) * 2.6;
            let end = p + Vec2::new(angle.cos(), angle.sin()) * s * (0.85 + 0.2 * unit(i * 31 + j, 3));
            fx.p.line_segment([p, end], Stroke::new(0.6_f32, fx.add(Color32::WHITE, 0.45 * a)));
            fx.p.circle_filled(end, 0.9, fx.add(Color32::WHITE, 0.6 * a));
        }
    }
}

fn pollen(fx: &Fx) {
    for i in 0..fx.count(80.0) {
        let p = fx.drift(i, Vec2::new(10.0, -6.0), 16.0, 10.0);
        let tw = 0.4 + 0.6 * fx.twinkle(i, 1.0);
        let c = mix(rgb(255, 230, 120), rgb(255, 250, 200), unit(i, 3));
        fx.glow(p, 5.0 + 4.0 * unit(i, 4), c, 0.35 * tw);
        fx.p.circle_filled(p, 1.0, fx.add(c, 0.8 * tw));
    }
}

fn clouds(fx: &Fx) {
    for i in 0..fx.count(7.0) {
        let size = 60.0 + 80.0 * unit(i, 1);
        let span = fx.w() + size * 6.0;
        let x = fx.r.left() - size * 3.0
            + (unit(i, 2) * span + fx.t * (6.0 + 10.0 * unit(i, 3))).rem_euclid(span);
        let y = fx.r.top() + (0.08 + 0.55 * unit(i, 4)) * fx.h();
        for j in 0..8u32 {
            let s = i * 17 + j;
            let off = Vec2::new((unit(s, 5) - 0.5) * 2.6 * size, -unit(s, 6) * 0.55 * size);
            let r = size * (0.45 + 0.4 * unit(s, 7));
            fx.blob(Pos2::new(x, y) + off + Vec2::new(0.0, r * 0.25), r * 1.1, r * 0.55, fx.col(rgb(150, 160, 185), 0.07));
            fx.blob(Pos2::new(x, y) + off, r, r * 0.7, fx.col(Color32::WHITE, 0.14));
        }
    }
}

fn magic_dust(fx: &Fx) {
    for i in 0..fx.count(60.0) {
        let p = fx.drift(i, Vec2::new(4.0, -18.0), 22.0, 20.0);
        let hue = (0.72 + unit(i, 1) * 0.38 + fx.t * 0.03).fract();
        let c = hsv(hue, 0.55, 1.0);
        let tw = fx.twinkle(i, 2.5).powi(3);
        fx.glow(p, 10.0, c, 0.22);
        fx.sparkle(p, 3.0 + 6.0 * unit(i, 2), c, 0.25 + 0.75 * tw, fx.t * 0.5);
        for j in 1..4 {
            let q = p + Vec2::new(0.0, j as f32 * 5.0);
            fx.p.circle_filled(q, 1.0, fx.add(c, 0.3 / j as f32));
        }
    }
}

fn aurora(fx: &Fx) {
    let colors = [rgb(60, 255, 160), rgb(60, 205, 255), rgb(190, 90, 255)];
    let n = 72u32;
    for (band, &color) in colors.iter().enumerate() {
        let b = band as f32;
        let base = fx.r.top() + fx.h() * (0.2 + 0.1 * b);
        let height = fx.h() * (0.3 - 0.05 * b);
        let top_color = mix(color, rgb(255, 80, 200), 0.6);
        let mut m = Mesh::default();
        for s in 0..=n {
            let f = s as f32 / n as f32;
            let x = fx.r.left() + f * fx.w();
            let y = base
                + (f * 5.0 + fx.t * 0.15 + b * 1.7).sin() * fx.h() * 0.06
                + (f * 11.0 - fx.t * 0.27 + b).sin() * fx.h() * 0.025;
            let striation = 0.45
                + 0.55
                    * ((f * 60.0 + fx.t * 0.8 + b * 3.0).sin() * 0.5 + 0.5)
                    * ((f * 23.0 - fx.t * 0.5).sin() * 0.5 + 0.5);
            let envelope = (f * PI).sin().powf(0.6);
            let hh = height * (0.7 + 0.3 * (f * 7.0 + fx.t * 0.2 + b).sin());
            let a = striation * envelope;
            m.colored_vertex(Pos2::new(x, y - hh), CLEAR);
            m.colored_vertex(Pos2::new(x, y - hh * 0.45), fx.add(top_color, 0.12 * a));
            m.colored_vertex(Pos2::new(x, y), fx.add(color, 0.6 * a));
            m.colored_vertex(Pos2::new(x, y + 12.0), CLEAR);
        }
        for s in 0..n {
            for k in 0..3 {
                let a = s * 4 + k;
                let c = a + 4;
                m.add_triangle(a, a + 1, c);
                m.add_triangle(a + 1, c + 1, c);
            }
        }
        fx.mesh(m);
    }
}

fn starfield(fx: &Fx) {
    let c = fx.r.center();
    let reach = fx.w().hypot(fx.h()) * 0.5;
    for i in 0..fx.count(220.0) {
        let z = 1.0 - (fx.t * 0.22 * (0.6 + 0.8 * unit(i, 4)) + unit(i, 1)).fract();
        let angle = unit(i, 3) * TAU;
        let dir = Vec2::new(angle.cos(), angle.sin());
        let spread = 0.04 + 0.96 * unit(i, 2);
        let d = spread * reach * 0.12 / z.max(0.02);
        let d_prev = spread * reach * 0.12 / (z + 0.05);
        let near = (1.0 - z).powf(1.5);
        let color = mix(rgb(170, 200, 255), Color32::WHITE, unit(i, 5));
        let head = c + dir * d;
        fx.streak(head, c + dir * d_prev, 0.6 + 2.2 * near, fx.add(color, near));
        if near > 0.5 {
            fx.glow(head, 6.0 * near, color, 0.35 * near);
        }
    }
}

fn floating_stars(fx: &Fx) {
    for i in 0..fx.count(22.0) {
        let p = fx.drift(i, Vec2::new(6.0, -12.0), 18.0, 30.0);
        let s = 4.0 + 7.0 * unit(i, 1);
        let dir = if unit(i, 2) > 0.5 { 1.0 } else { -1.0 };
        let tw = 0.5 + 0.5 * fx.twinkle(i, 1.4);
        let color = mix(rgb(255, 215, 110), rgb(255, 245, 200), unit(i, 3));
        fx.glow(p, s * 4.0, color, 0.3 * tw);
        let pts = star_pts(p, s, s * 0.45, 5, fx.t * 0.3 * dir + unit(i, 4) * TAU);
        fx.fan(p, &pts, fx.col(rgb(255, 252, 230), 0.95 * tw), fx.col(color, 0.85 * tw));
    }
}

fn meteors(fx: &Fx, shower: bool) {
    fx.backdrop_stars(if shower { 70.0 } else { 110.0 });
    let count = if shower { 12 } else { 3 };
    for i in 0..count {
        let period = if shower { 2.5 + 2.0 * unit(i, 9) } else { 5.0 + 4.0 * unit(i, 9) };
        let (k, phase) = fx.cycle(i, period);
        let life = if shower { 0.45 } else { 0.3 };
        if phase > life {
            continue;
        }
        let f = phase / life;
        let s = seed(i, k);
        let start = fx.at(unit(s, 2) * 1.1 - 0.15, unit(s, 3) * 0.45 - 0.05);
        let angle = if shower { 0.6 + (unit(s, 4) - 0.5) * 0.12 } else { 0.25 + unit(s, 4) * 0.5 };
        let dir = Vec2::new(angle.cos(), angle.sin());
        let head = start + dir * fx.w() * 0.7 * f;
        let b = (f * PI).sin().powf(0.7);
        let len = if shower { 150.0 } else { 240.0 } * b;
        let color = mix(rgb(200, 220, 255), rgb(255, 240, 210), unit(s, 5));
        fx.streak(head, head - dir * len, if shower { 2.4 } else { 3.2 }, fx.add(color, 0.9 * b));
        fx.streak(head, head - dir * len * 0.4, 6.0, fx.add(color, 0.2 * b));
        fx.glow(head, 16.0, color, 0.6 * b);
        if !shower {
            fx.sparkle(head, 10.0, color, b, fx.t * 3.0);
        }
    }
}

fn galaxy(fx: &Fx) {
    fx.backdrop_stars(80.0);
    let c = fx.r.center();
    let s = fx.min_side() * 0.45;
    let spin = fx.t * 0.05;
    let tilt = 0.35_f32;
    fx.radial(
        c,
        s * 1.1,
        s * 0.6,
        &[(0.0, fx.add(rgb(130, 100, 210), 0.22)), (0.5, fx.add(rgb(80, 70, 170), 0.08)), (1.0, CLEAR)],
    );
    for i in 0..420u32 {
        let arm = (i % 2) as f32;
        let f = unit(i, 1);
        let r = s * (0.06 + 0.94 * f.powf(0.8));
        let angle = arm * PI + f * 3.2 * PI + (unit(i, 2) - 0.5) * 0.7 * (1.0 - f * 0.5) + spin;
        let jitter = (unit(i, 3) - 0.5) * s * 0.06;
        let local = Vec2::new(angle.cos() * (r + jitter), angle.sin() * (r + jitter) * 0.5);
        let pos = c + rot(local, tilt);
        let mut color = mix(rgb(255, 220, 170), rgb(140, 170, 255), f);
        if unit(i, 6) > 0.93 {
            color = rgb(255, 120, 200);
        }
        let a = 0.45 + 0.55 * unit(i, 4) * (1.0 - f * 0.5);
        fx.p.circle_filled(pos, 0.7 + 1.2 * unit(i, 5), fx.add(color, a));
        if unit(i, 7) > 0.88 {
            fx.glow(pos, 7.0, color, 0.3);
        }
    }
    fx.radial(
        c,
        s * 0.4,
        s * 0.26,
        &[(0.0, fx.add(rgb(255, 235, 200), 0.85)), (0.3, fx.add(rgb(255, 200, 150), 0.35)), (1.0, CLEAR)],
    );
}

fn black_hole(fx: &Fx) {
    fx.backdrop_stars(90.0);
    let c = fx.r.center();
    let r = fx.min_side() * 0.11;
    let squash = 0.28;
    let hot = rgb(255, 225, 170);
    let warm = rgb(255, 130, 50);
    fx.glow(c, r * 6.0, warm, 0.2);
    let mut back = Vec::new();
    let mut front = Vec::new();
    for i in 0..420u32 {
        let d = 1.6 + 2.6 * unit(i, 1).powf(1.5);
        let angle = unit(i, 2) * TAU + fx.t * 1.2 / d.powf(1.5);
        let pos = c + Vec2::new(angle.cos() * d * r, angle.sin() * d * r * squash);
        let doppler = 0.5 + 0.5 * -angle.cos();
        let color = mix(hot, warm, (d - 1.6) / 2.6);
        let item = (pos, 0.8 + unit(i, 3), fx.add(color, 0.65 * doppler));
        if angle.sin() > 0.0 {
            front.push(item);
        } else {
            back.push(item);
        }
    }
    let disk = |start: f32| {
        fx.soft_ring(c, r * 2.6, r * 2.2, squash, start, PI, |f| {
            let a = start + PI * f;
            fx.add(warm, 0.18 + 0.2 * -a.cos())
        });
    };
    disk(PI);
    for &(pos, size, color) in &back {
        fx.p.circle_filled(pos, size, color);
    }
    fx.soft_ring(c, r * 1.75, r * 0.8, 0.82, PI, PI, |f| fx.add(hot, 0.55 * (f * PI).sin()));
    fx.soft_ring(c, r * 1.45, r * 0.5, 0.7, 0.0, PI, |f| fx.add(warm, 0.3 * (f * PI).sin()));
    fx.p.circle_filled(c, r, fx.col(Color32::BLACK, 0.95));
    fx.soft_ring(c, r * 1.04, r * 0.3, 1.0, 0.0, TAU, |_| fx.add(hot, 0.9));
    disk(0.0);
    for &(pos, size, color) in &front {
        fx.p.circle_filled(pos, size, color);
    }
}

fn glowing_particles(fx: &Fx) {
    for i in 0..fx.count(40.0) {
        let p = fx.drift(i, Vec2::new(0.0, -14.0), 30.0, 40.0);
        let color = hsv(0.45 + 0.3 * unit(i, 1), 0.6, 1.0);
        let pulse = 0.4 + 0.6 * fx.twinkle(i, 0.8);
        fx.glow(p, 10.0 + 24.0 * unit(i, 2), color, 0.35 * pulse);
        fx.glow(p, 3.0, mix(color, Color32::WHITE, 0.6), 0.8 * pulse);
    }
}

fn pulses(fx: &Fx) {
    for i in 0..5u32 {
        let p = fx.wander(i, 0.05);
        let r = fx.min_side() * (0.3 + 0.3 * unit(i, 1));
        let breathe = fx.twinkle(i, 0.6);
        let color = hsv((unit(i, 2) + fx.t * 0.02).fract(), 0.55, 1.0);
        fx.glow(p, r * (0.8 + 0.2 * breathe), color, 0.1 + 0.25 * breathe);
    }
}

fn golden_dust(fx: &Fx) {
    let gold = rgb(255, 205, 110);
    for beam in 0..2 {
        let b = beam as f32;
        let sway = (fx.t * 0.15 + b * 2.0).sin() * 0.05;
        let a = 0.12 + 0.05 * (fx.t * 0.4 + b * 1.3).sin();
        let x0 = 0.12 + 0.3 * b + sway;
        fx.quad(
            [
                fx.at(x0, 0.0),
                fx.at(x0 + 0.18, 0.0),
                fx.at(x0 + 0.62, 1.0),
                fx.at(x0 + 0.3, 1.0),
            ],
            [fx.add(gold, a), fx.add(gold, a), CLEAR, CLEAR],
        );
    }
    for i in 0..fx.count(90.0) {
        let p = fx.drift(i, Vec2::new(5.0, -6.0), 20.0, 10.0);
        let tw = fx.twinkle(i, 1.6).powi(4);
        fx.p.circle_filled(p, 0.8 + 0.8 * unit(i, 1), fx.add(gold, 0.6 + 0.4 * tw));
        fx.glow(p, 6.0, gold, 0.2);
        if tw > 0.7 {
            fx.sparkle(p, 6.0, gold, (tw - 0.7) / 0.3, 0.0);
        }
    }
}

fn confetti(fx: &Fx) {
    let palette = [
        rgb(255, 80, 110),
        rgb(255, 200, 60),
        rgb(70, 200, 255),
        rgb(120, 230, 120),
        rgb(190, 110, 255),
        rgb(255, 140, 60),
    ];
    for i in 0..fx.count(72.0) {
        let depth = 0.5 + 0.5 * unit(i, 1);
        let p = fx.drift(i, Vec2::new(12.0, 75.0) * depth, 30.0, 20.0);
        let color = pick(&palette, i);
        let spin = fx.t * (1.0 + 2.0 * unit(i, 2)) + unit(i, 3) * TAU;
        let flip = (fx.t * (2.0 + 3.0 * unit(i, 4)) + unit(i, 5) * TAU).cos();
        let shade = if flip > 0.0 {
            mix(color, Color32::WHITE, 0.25 * flip)
        } else {
            scale_rgb(color, 0.7)
        };
        let a = 0.6 + 0.35 * depth;
        if unit(i, 6) > 0.82 {
            let pts: Vec<Pos2> = (0..8)
                .map(|j| {
                    let f = j as f32;
                    p + rot(Vec2::new(f * 2.2 - 8.0, (f * 1.3 + fx.t * 6.0).sin() * 3.0), spin * 0.3)
                })
                .collect();
            fx.p.add(Shape::line(pts, Stroke::new(2.0_f32 * depth, fx.col(shade, a))));
            continue;
        }
        let half = Vec2::new(3.0 * depth * flip.abs().max(0.12), 5.5 * depth);
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|(x, y)| p + rot(Vec2::new(half.x * x, half.y * y), spin));
        fx.p.add(Shape::convex_polygon(corners.to_vec(), fx.col(shade, a), Stroke::NONE));
    }
}

fn dvd_logo(fx: &Fx) {
    let size = Vec2::new(120.0, 58.0);
    let span = fx.r.size() - size;
    if span.x <= 0.0 || span.y <= 0.0 {
        return;
    }
    let tx = fx.t * 70.0 / span.x;
    let ty = fx.t * 50.0 / span.y;
    let triangle = |v: f32| 1.0 - ((v.rem_euclid(2.0)) - 1.0).abs();
    let bounces = tx.floor() + ty.floor();
    let color = hsv((bounces * 0.17).fract(), 0.75, 1.0);
    let center = fx.r.left_top() + Vec2::new(triangle(tx) * span.x, triangle(ty) * span.y) + size * 0.5;
    fx.glow(center, 110.0, color, 0.25);
    fx.p.text(
        center + Vec2::new(0.0, -8.0),
        Align2::CENTER_CENTER,
        "DVD",
        FontId::proportional(38.0),
        fx.col(color, 0.95),
    );
    let disc = ellipse(center + Vec2::new(0.0, 18.0), size.x * 0.42, 8.0, 0.0, 28);
    fx.fan(center + Vec2::new(0.0, 18.0), &disc, fx.col(color, 0.95), fx.col(color, 0.95));
    fx.p.text(
        center + Vec2::new(0.0, 18.0),
        Align2::CENTER_CENTER,
        "VIDEO",
        FontId::proportional(10.0),
        fx.col(rgb(10, 10, 20), 0.95),
    );
}

fn seaweed(fx: &Fx, count: u32) {
    for i in 0..count {
        let x = fx.r.left() + (i as f32 + unit(i, 1) * 0.6) / count as f32 * fx.w();
        let height = fx.h() * (0.15 + 0.2 * unit(i, 2));
        let width = 5.0 + 4.0 * unit(i, 3);
        let segments = 14u32;
        let mut m = Mesh::default();
        for j in 0..=segments {
            let f = j as f32 / segments as f32;
            let cx = x + (fx.t * 1.1 + f * 3.0 + unit(i, 4) * TAU).sin() * f * f * 22.0;
            let y = fx.r.bottom() - f * height;
            let half = width * (1.0 - f * 0.85);
            let color = fx.col(mix(rgb(20, 90, 50), rgb(90, 200, 110), f), 0.6);
            m.colored_vertex(Pos2::new(cx - half, y), color);
            m.colored_vertex(Pos2::new(cx + half, y), color);
        }
        for j in 0..segments {
            let a = j * 2;
            m.add_triangle(a, a + 1, a + 2);
            m.add_triangle(a + 1, a + 3, a + 2);
        }
        fx.mesh(m);
    }
}

fn god_rays(fx: &Fx, count: u32, a: f32) {
    for i in 0..count {
        let f = (i as f32 + 0.5) / count as f32;
        let sway = (fx.t * 0.3 + i as f32 * 1.7).sin() * 0.04;
        let flicker = 0.6 + 0.4 * (fx.t * 0.7 + i as f32 * 2.3).sin();
        let x = f + sway;
        let w = 0.025 + 0.03 * unit(i, 1);
        fx.quad(
            [fx.at(x - w, 0.0), fx.at(x + w, 0.0), fx.at(x + w * 3.0 + 0.12, 1.0), fx.at(x - w * 3.0 + 0.12, 1.0)],
            [fx.add(rgb(170, 230, 255), a * flicker), fx.add(rgb(170, 230, 255), a * flicker), CLEAR, CLEAR],
        );
    }
}

fn aquarium(fx: &Fx) {
    fx.vgrad(fx.r, fx.col(rgb(40, 140, 200), 0.1), fx.col(rgb(5, 30, 70), 0.3));
    god_rays(fx, 5, 0.12);
    seaweed(fx, fx.count(10.0));
    let palette = [rgb(255, 140, 40), rgb(255, 215, 60), rgb(60, 140, 255), rgb(255, 110, 170), rgb(90, 230, 200)];
    for i in 0..fx.count(9.0) {
        let depth = 0.5 + 0.5 * unit(i, 1);
        let dir = if unit(i, 2) > 0.5 { 1.0 } else { -1.0 };
        let len = (20.0 + 22.0 * unit(i, 3)) * depth;
        let span = fx.w() + len * 4.0;
        let x = fx.r.left() - len * 2.0
            + (unit(i, 4) * span + dir * fx.t * (25.0 + 35.0 * unit(i, 5)) * depth).rem_euclid(span);
        let y = fx.r.top() + fx.h() * (0.15 + 0.6 * unit(i, 6)) + (fx.t * 0.8 + unit(i, 7) * TAU).sin() * 12.0;
        let p = Pos2::new(x, y);
        let color = pick(&palette, i);
        let a = 0.55 + 0.4 * depth;
        let at = |v: Vec2| p + Vec2::new(v.x * dir, v.y);
        let wag = (fx.t * 7.0 + unit(i, 8) * TAU).sin() * len * 0.12;
        fx.p.add(Shape::convex_polygon(
            vec![at(Vec2::new(-len * 0.38, 0.0)), at(Vec2::new(-len * 0.75, -len * 0.25 + wag)), at(Vec2::new(-len * 0.68, wag * 0.3)), at(Vec2::new(-len * 0.75, len * 0.25 + wag))],
            fx.col(scale_rgb(color, 0.8), a),
            Stroke::NONE,
        ));
        fx.p.add(Shape::convex_polygon(
            vec![at(Vec2::new(-len * 0.1, -len * 0.18)), at(Vec2::new(len * 0.05, -len * 0.36)), at(Vec2::new(len * 0.2, -len * 0.16))],
            fx.col(scale_rgb(color, 0.8), a),
            Stroke::NONE,
        ));
        let body = ellipse(p, len * 0.5, len * 0.22, 0.0, 20);
        fx.fan(at(Vec2::new(len * 0.1, -len * 0.05)), &body, fx.col(mix(color, Color32::WHITE, 0.45), a), fx.col(color, a));
        if i % 3 == 0 {
            for band in [-0.05_f32, 0.22] {
                let stripe = ellipse(at(Vec2::new(len * band, 0.0)), len * 0.05, len * 0.19, 0.0, 10);
                fx.fan(at(Vec2::new(len * band, 0.0)), &stripe, fx.col(Color32::WHITE, a * 0.9), fx.col(Color32::WHITE, a * 0.9));
            }
        }
        let eye = at(Vec2::new(len * 0.33, -len * 0.04));
        fx.p.circle_filled(eye, len * 0.06, fx.col(Color32::WHITE, a));
        fx.p.circle_filled(eye, len * 0.035, fx.col(rgb(10, 10, 20), a));
    }
    for i in 0..fx.count(14.0) {
        let p = fx.drift(i + 500, Vec2::new(0.0, -50.0), 6.0, 10.0);
        bubble(fx, p, 2.0 + 2.5 * unit(i + 500, 1), 0.8);
    }
}

fn koi_pond(fx: &Fx) {
    fx.vgrad(fx.r, fx.col(rgb(10, 70, 80), 0.22), fx.col(rgb(5, 35, 45), 0.35));
    for i in 0..fx.count(14.0) {
        fx.glow(fx.wander(i + 300, 0.15), 40.0 + 30.0 * unit(i + 300, 1), rgb(120, 230, 220), 0.06);
    }
    for i in 0..fx.count(6.0) {
        let len = 60.0 + 40.0 * unit(i, 1);
        let speed = 0.6 + 0.6 * unit(i, 2);
        let path = |s: f32| {
            fx.at(
                0.5 + 0.4 * (s * 0.13 * speed + unit(i, 3) * TAU).sin(),
                0.5 + 0.38 * (s * 0.17 * speed + unit(i, 4) * TAU).sin(),
            )
        };
        let segments = 12u32;
        let points: Vec<Pos2> = (0..segments).map(|j| path(fx.t - j as f32 * 0.075 * len / 80.0 / speed)).collect();
        let radius = |j: u32| len * 0.1 * (1.0 - j as f32 / segments as f32).powf(0.7) + 1.0;
        for (j, &q) in points.iter().enumerate().rev() {
            fx.p.circle_filled(q + Vec2::new(6.0, 9.0), radius(j as u32), fx.col(Color32::BLACK, 0.12));
        }
        let tail = points[segments as usize - 1];
        let tail_dir = (points[segments as usize - 2] - tail).normalized();
        let perp = Vec2::new(-tail_dir.y, tail_dir.x);
        let wag = (fx.t * 5.0 + unit(i, 5) * TAU).sin() * 0.4;
        fx.p.add(Shape::convex_polygon(
            vec![tail, tail - tail_dir * len * 0.2 + perp * len * (0.12 + wag * 0.1), tail - tail_dir * len * 0.2 - perp * len * (0.12 - wag * 0.1)],
            fx.col(rgb(255, 240, 230), 0.6),
            Stroke::NONE,
        ));
        let fin_at = points[2];
        let dir = (points[1] - points[3]).normalized();
        let side = Vec2::new(-dir.y, dir.x);
        for sgn in [-1.0_f32, 1.0] {
            let fin = ellipse(fin_at + side * sgn * len * 0.11, len * 0.08, len * 0.035, (side * sgn).angle() + 0.6 * sgn, 10);
            fx.fan(fin_at + side * sgn * len * 0.11, &fin, fx.col(rgb(255, 245, 235), 0.6), fx.col(rgb(255, 245, 235), 0.4));
        }
        for (j, &q) in points.iter().enumerate().rev() {
            let patch = unit(i * 13 + j as u32, 6) > 0.45;
            let color = if patch { rgb(255, 110, 40) } else { rgb(255, 248, 240) };
            fx.p.circle_filled(q, radius(j as u32), fx.col(color, 0.9));
        }
    }
    for i in 0..fx.count(5.0) {
        let c = fx.wander(i + 700, 0.02);
        let r = 22.0 + 16.0 * unit(i + 700, 1);
        let turn = fx.t * 0.05 + unit(i + 700, 2) * TAU;
        let pts: Vec<Pos2> = (0..=28)
            .map(|j| {
                let a = turn + 0.35 + j as f32 / 28.0 * (TAU - 0.7);
                c + Vec2::new(a.cos(), a.sin()) * r
            })
            .collect();
        fx.fan(c, &pts, fx.col(rgb(110, 190, 90), 0.85), fx.col(rgb(50, 130, 60), 0.85));
        for j in 0..6 {
            let a = turn + 0.6 + j as f32 * 0.95;
            fx.p.line_segment([c, c + Vec2::new(a.cos(), a.sin()) * r * 0.85], Stroke::new(0.8_f32, fx.col(rgb(40, 100, 45), 0.6)));
        }
        if unit(i + 700, 3) > 0.5 {
            for j in 0..6 {
                let a = turn + j as f32 / 6.0 * TAU;
                let pc = c + Vec2::new(a.cos(), a.sin()) * r * 0.22;
                let petal = ellipse(pc, r * 0.24, r * 0.1, a, 10);
                fx.fan(pc, &petal, fx.col(rgb(255, 235, 245), 0.95), fx.col(rgb(250, 150, 200), 0.95));
            }
            fx.p.circle_filled(c, r * 0.08, fx.col(rgb(255, 210, 80), 0.95));
        }
    }
}

fn matrix(fx: &Fx) {
    let glyphs: Vec<char> = "0123456789ABCDEFXYZ<>=+*#$%&@:".chars().collect();
    let cell = 16.0_f32;
    let columns = (fx.w() / cell) as u32 + 1;
    for c in 0..columns {
        let near = unit(c, 5) > 0.35;
        let size = if near { 14.0 } else { 10.0 };
        let speed = (80.0 + 120.0 * unit(c, 1)) * if near { 1.0 } else { 0.6 };
        let trail = 8 + (unit(c, 2) * 18.0) as u32;
        let total = fx.h() + trail as f32 * cell + 40.0;
        let head = (fx.t * speed + unit(c, 3) * total).rem_euclid(total);
        let head_row = (head / cell).floor();
        let x = fx.r.left() + c as f32 * cell + cell * 0.5;
        for j in 0..trail {
            let row = head_row - j as f32;
            let y = fx.r.top() + row * cell;
            if y < fx.r.top() - cell || y > fx.r.bottom() + cell {
                continue;
            }
            let g = seed(c * 131 + row.max(0.0) as u32, (fx.t * (2.0 + unit(c, 4) * 4.0)) as u32 + j / 3);
            let ch = glyphs[(unit(g, 1) * glyphs.len() as f32) as usize % glyphs.len()];
            let f = j as f32 / trail as f32;
            let dim = if near { 1.0 } else { 0.5 };
            let color = if j == 0 {
                fx.glow(Pos2::new(x, y), 12.0, rgb(120, 255, 160), 0.35 * dim);
                fx.add(rgb(225, 255, 235), 0.95 * dim)
            } else {
                fx.add(rgb(40, 255, 110), (1.0 - f).powf(1.5) * 0.75 * dim)
            };
            fx.p.text(Pos2::new(x, y), Align2::CENTER_CENTER, ch, FontId::monospace(size), color);
        }
    }
}

fn glitch(fx: &Fx) {
    let tick = (fx.t * 14.0) as u32;
    let burst_cycle = (fx.t / 2.2) as u32;
    let bursting = (fx.t / 2.2).fract() < 0.18 + 0.12 * unit(burst_cycle, 1);
    let intensity = if bursting { 1.0 } else { 0.2 };
    let bands = if bursting { 12 } else { 2 };
    for b in 0..bands {
        let s = seed(tick, b);
        let y = fx.r.top() + unit(s, 1) * fx.h();
        let height = 2.0 + unit(s, 2).powi(2) * 34.0;
        let shift = (unit(s, 3) - 0.5) * 50.0 * intensity;
        let x0 = fx.r.left() + unit(s, 4) * fx.w() * 0.5;
        let width = fx.w() * (0.25 + 0.75 * unit(s, 5));
        let band = Rect::from_min_size(Pos2::new(x0 + shift, y), Vec2::new(width, height));
        fx.p.rect_filled(band, 0.0, fx.add(rgb(255, 40, 90), 0.28 * intensity));
        fx.p.rect_filled(band.translate(Vec2::new(7.0, 1.0)), 0.0, fx.add(rgb(40, 230, 255), 0.25 * intensity));
        fx.p.rect_filled(band.shrink2(Vec2::new(0.0, height * 0.4)), 0.0, fx.add(Color32::WHITE, 0.12 * intensity));
    }
    if bursting {
        let palette = [Color32::WHITE, rgb(255, 60, 200), rgb(60, 255, 230), rgb(255, 230, 60)];
        for b in 0..26 {
            let s = seed(tick + 777, b);
            let block = Rect::from_min_size(
                fx.at(unit(s, 1), unit(s, 2)),
                Vec2::new(4.0 + unit(s, 3) * 26.0, 3.0 + unit(s, 4) * 10.0),
            );
            fx.p.rect_filled(block, 0.0, fx.add(pick(&palette, s), 0.45));
        }
    }
    let scan = fx.r.top() + (fx.t * 120.0).rem_euclid(fx.h());
    fx.vgrad(
        Rect::from_min_max(Pos2::new(fx.r.left(), scan - 40.0), Pos2::new(fx.r.right(), scan)),
        CLEAR,
        fx.add(rgb(200, 230, 255), 0.08),
    );
    fx.p.rect_filled(
        Rect::from_min_size(Pos2::new(fx.r.left(), scan), Vec2::new(fx.w(), 1.5)),
        0.0,
        fx.add(Color32::WHITE, 0.2),
    );
}

fn bolt(a: Pos2, b: Pos2, salt: u32, levels: u32, displacement: f32) -> Vec<Pos2> {
    let mut pts = vec![a, b];
    let mut disp = displacement;
    for level in 0..levels {
        let mut next = Vec::with_capacity(pts.len() * 2);
        for (idx, pair) in pts.windows(2).enumerate() {
            let (p, q) = (pair[0], pair[1]);
            let d = q - p;
            let perp = Vec2::new(-d.y, d.x).normalized();
            let r = unit(salt.wrapping_mul(977).wrapping_add(level * 131 + idx as u32), 1) - 0.5;
            next.push(p);
            next.push(p + d * 0.5 + perp * r * disp);
        }
        next.push(*pts.last().unwrap_or(&b));
        pts = next;
        disp *= 0.55;
    }
    pts
}

fn lightning(fx: &Fx) {
    fx.vgrad(
        Rect::from_min_max(fx.r.left_top(), Pos2::new(fx.r.right(), fx.r.top() + fx.h() * 0.4)),
        fx.col(rgb(15, 15, 35), 0.3),
        CLEAR,
    );
    let period = 3.5;
    let k = (fx.t / period) as u32;
    let phase = (fx.t / period).fract() * period;
    if phase > 0.7 {
        return;
    }
    let step = (phase * 18.0) as u32;
    let b = (-phase * 5.0).exp() * if step % 2 == 0 { 1.0 } else { 0.45 };
    fx.p.rect_filled(fx.r, 0.0, fx.add(rgb(170, 180, 255), 0.2 * b));
    let start = fx.at(0.2 + 0.6 * unit(k, 1), -0.02);
    let end = fx.at(0.2 + 0.6 * unit(k, 1) + (unit(k, 2) - 0.5) * 0.4, 0.65 + 0.3 * unit(k, 3));
    let len = (end - start).length();
    let pts = bolt(start, end, k, 7, len * 0.22);
    let color = rgb(160, 170, 255);
    for branch in 0..3u32 {
        let from = pts[(pts.len() as f32 * (0.2 + 0.2 * branch as f32)) as usize];
        let angle = PI / 2.0 + (unit(k * 7 + branch, 4) - 0.5) * 1.6;
        let to = from + Vec2::new(angle.cos(), angle.sin()) * len * (0.2 + 0.15 * unit(k * 7 + branch, 5));
        fx.glow_line(&bolt(from, to, k * 31 + branch, 5, len * 0.08), 1.0, color, 0.55 * b);
    }
    fx.glow_line(&pts, 2.0, color, b);
    fx.glow(start, 120.0, color, 0.3 * b);
}

fn fire(fx: &Fx) {
    fx.vgrad(
        Rect::from_min_max(Pos2::new(fx.r.left(), fx.r.bottom() - fx.h() * 0.4), fx.r.right_bottom()),
        CLEAR,
        fx.add(rgb(255, 80, 20), 0.25),
    );
    for i in 0..fx.count(40.0) {
        let x = fx.r.left() + unit(i, 1) * fx.w();
        let f = (fx.t * (0.6 + 0.6 * unit(i, 2)) + unit(i, 3)).fract();
        let y = fx.r.bottom() + 20.0 - f * fx.h() * (0.22 + 0.2 * unit(i, 4));
        let r = (45.0 + 35.0 * unit(i, 5)) * (1.0 - f) * 0.75;
        let color = mix(rgb(255, 210, 90), rgb(230, 50, 20), f);
        fx.glow(Pos2::new(x + (fx.t * 2.0 + i as f32).sin() * 12.0 * f, y), r, color, 0.45 * (1.0 - f));
    }
    for i in 0..fx.count(70.0) {
        let f = (fx.t * (0.12 + 0.15 * unit(i, 2)) + unit(i, 3)).fract();
        let sway = (fx.t * (1.0 + unit(i, 4)) * 1.5 + unit(i, 5) * TAU).sin() * 30.0 * f;
        let p = Pos2::new(fx.r.left() + unit(i, 1) * fx.w() + sway, fx.r.bottom() - f * fx.h() * 1.05);
        let flicker = 0.6 + 0.4 * fx.twinkle(i, 6.0);
        let color = mix(rgb(255, 230, 150), rgb(255, 80, 20), f);
        let a = (1.0 - f).powf(1.2) * flicker;
        let size = 1.0 + 1.4 * unit(i, 6);
        fx.streak(p, p + Vec2::new(-sway * 0.05, 8.0), size * 1.6, fx.add(color, 0.6 * a));
        fx.p.circle_filled(p, size, fx.add(color, 0.9 * a));
        fx.glow(p, 8.0, color, 0.35 * a);
    }
}

fn ecg(ph: f32) -> f32 {
    let bump = |c: f32, w: f32, a: f32| a * (-((ph - c) / w).powi(2)).exp();
    bump(0.12, 0.03, 0.12) + bump(0.245, 0.008, -0.12) + bump(0.27, 0.012, 1.0) + bump(0.295, 0.01, -0.28)
        + bump(0.48, 0.05, 0.25)
}

fn heartbeat(fx: &Fx) {
    let green = rgb(60, 255, 150);
    let mut x = fx.r.left();
    while x < fx.r.right() {
        fx.p.line_segment([Pos2::new(x, fx.r.top()), Pos2::new(x, fx.r.bottom())], Stroke::new(1.0_f32, fx.add(green, 0.04)));
        x += 24.0;
    }
    let mut y = fx.r.top();
    while y < fx.r.bottom() {
        fx.p.line_segment([Pos2::new(fx.r.left(), y), Pos2::new(fx.r.right(), y)], Stroke::new(1.0_f32, fx.add(green, 0.04)));
        y += 24.0;
    }
    let period = 0.85;
    let speed = fx.w() / 3.0;
    let trail = 0.9 * fx.w();
    let amp = fx.h() * 0.13;
    let base = fx.r.center().y;
    let point = |tt: f32| {
        Pos2::new(fx.r.left() + (tt * speed).rem_euclid(fx.w()), base - ecg((tt / period).rem_euclid(1.0)) * amp)
    };
    let chunks = 24;
    let per = 30;
    for c in 0..chunks {
        let mut pts = Vec::with_capacity(per + 1);
        for s in 0..=per {
            let dx = (c * per + s) as f32 / (chunks * per) as f32 * trail;
            let q = point(fx.t - dx / speed);
            if let Some(&last) = pts.last() {
                let last: Pos2 = last;
                if (q.x - last.x).abs() > fx.w() * 0.5 {
                    fx.glow_line(&pts, 1.6, green, (1.0 - c as f32 / chunks as f32).powf(1.5));
                    pts.clear();
                }
            }
            pts.push(q);
        }
        fx.glow_line(&pts, 1.6, green, (1.0 - c as f32 / chunks as f32).powf(1.5));
    }
    let head = point(fx.t);
    fx.glow(head, 22.0, green, 0.7);
    fx.p.circle_filled(head, 2.5, fx.add(Color32::WHITE, 0.95));
    let beat = (fx.t / period).rem_euclid(1.0);
    let pulse = (-((beat - 0.27).max(0.0)) * 8.0).exp() * if beat >= 0.27 { 1.0 } else { 0.0 };
    fx.glow(fx.r.center(), fx.min_side() * 0.7, rgb(255, 60, 90), 0.12 * pulse);
}

fn ripples(fx: &Fx) {
    for i in 0..fx.count(7.0) {
        let (k, f) = fx.cycle(i, 3.0 + 2.0 * unit(i, 1));
        let s = seed(i, k);
        let c = fx.at(unit(s, 1), unit(s, 2));
        let size = 60.0 + 70.0 * unit(s, 3);
        for ring in 0..3 {
            let rf = f - ring as f32 * 0.12;
            if rf <= 0.0 {
                continue;
            }
            let r = rf * size;
            let a = (1.0 - rf).powi(2) * (0.5 - ring as f32 * 0.12);
            fx.soft_ring(c, r * 0.93, 5.0 + 6.0 * rf, 0.45, 0.0, TAU, |_| fx.col(Color32::BLACK, a * 0.35));
            fx.soft_ring(c, r, 5.0 + 8.0 * rf, 0.45, 0.0, TAU, |f| fx.add(rgb(170, 230, 255), a * (0.7 + 0.3 * (f * TAU).sin())));
        }
    }
}

fn underwater(fx: &Fx) {
    fx.vgrad(fx.r, fx.col(rgb(30, 120, 170), 0.12), fx.col(rgb(0, 20, 50), 0.35));
    god_rays(fx, 7, 0.1);
    for i in 0..fx.count(30.0) {
        let p = fx.wander(i + 100, 0.2);
        let p = Pos2::new(p.x, fx.r.top() + (p.y - fx.r.top()) * 0.4);
        fx.glow(p, 20.0 + 25.0 * unit(i + 100, 1), rgb(130, 240, 230), 0.06 + 0.04 * fx.twinkle(i, 0.8));
    }
    for i in 0..fx.count(60.0) {
        let p = fx.drift(i, Vec2::new(3.0, 6.0), 6.0, 10.0);
        fx.p.circle_filled(p, 0.6 + 0.8 * unit(i, 1), fx.add(rgb(210, 240, 255), 0.3));
    }
    for i in 0..fx.count(16.0) {
        let p = fx.drift(i + 400, Vec2::new(0.0, -45.0), 8.0, 10.0);
        bubble(fx, p, 2.0 + 4.0 * unit(i + 400, 1), 0.8);
    }
}

fn neon(fx: &Fx) {
    let n = fx.count(42.0).min(70);
    let nodes: Vec<(Pos2, Color32)> = (0..n)
        .map(|i| (fx.wander(i, 0.15), mix(rgb(255, 60, 200), rgb(60, 230, 255), unit(i, 5))))
        .collect();
    let max_d = 160.0;
    for a in 0..nodes.len() {
        for b in a + 1..nodes.len() {
            let d = nodes[a].0.distance(nodes[b].0);
            if d < max_d {
                let alpha = (1.0 - d / max_d).powi(2) * 0.55;
                fx.p.line_segment([nodes[a].0, nodes[b].0], Stroke::new(1.2_f32, fx.add(mix(nodes[a].1, nodes[b].1, 0.5), alpha)));
            }
        }
    }
    for (i, &(p, color)) in nodes.iter().enumerate() {
        let pulse = 0.6 + 0.4 * fx.twinkle(i as u32, 1.5);
        fx.glow(p, 12.0, color, 0.5 * pulse);
        fx.p.circle_filled(p, 2.0, fx.add(mix(color, Color32::WHITE, 0.6), 0.95));
    }
}

fn scanlines(fx: &Fx) {
    let mut y = fx.r.top();
    while y < fx.r.bottom() {
        fx.p.rect_filled(Rect::from_min_size(Pos2::new(fx.r.left(), y), Vec2::new(fx.w(), 1.0)), 0.0, fx.col(Color32::BLACK, 0.22));
        y += 3.0;
    }
    let roll = fx.r.top() + (fx.t * 0.15).fract() * (fx.h() + 160.0) - 80.0;
    let glow = fx.add(rgb(200, 255, 220), 0.06);
    fx.vgrad(Rect::from_min_max(Pos2::new(fx.r.left(), roll - 60.0), Pos2::new(fx.r.right(), roll)), CLEAR, glow);
    fx.vgrad(Rect::from_min_max(Pos2::new(fx.r.left(), roll), Pos2::new(fx.r.right(), roll + 20.0)), glow, CLEAR);
    fx.p.rect_filled(fx.r, 0.0, fx.add(Color32::WHITE, 0.015 * ((fx.t * 60.0).sin() * 0.5 + 0.5)));
    fx.vignette(fx.col(Color32::BLACK, 0.55));
}

fn aberration(fx: &Fx) {
    let s = 0.5 + 0.5 * (fx.t * 0.7).sin();
    let depth = fx.min_side() * (0.12 + 0.05 * s);
    let r = fx.r;
    let red = fx.add(rgb(255, 40, 70), 0.26);
    let cyan = fx.add(rgb(40, 200, 255), 0.26);
    fx.hgrad(Rect::from_min_max(r.left_top(), Pos2::new(r.left() + depth, r.bottom())), red, CLEAR);
    fx.hgrad(Rect::from_min_max(Pos2::new(r.right() - depth, r.top()), r.right_bottom()), CLEAR, cyan);
    fx.vgrad(Rect::from_min_max(r.left_top(), Pos2::new(r.right(), r.top() + depth * 0.7)), fx.add(rgb(255, 60, 220), 0.16), CLEAR);
    fx.vgrad(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - depth * 0.7), r.right_bottom()), CLEAR, fx.add(rgb(60, 110, 255), 0.2));
    let inset = r.shrink(10.0 + 6.0 * s);
    let offset = 2.0 + 3.0 * s;
    fx.p.rect_stroke(inset.translate(Vec2::new(-offset, 0.0)), 12.0, Stroke::new(1.5_f32, fx.add(rgb(255, 50, 80), 0.25)), StrokeKind::Middle);
    fx.p.rect_stroke(inset.translate(Vec2::new(offset, 0.0)), 12.0, Stroke::new(1.5_f32, fx.add(rgb(50, 220, 255), 0.25)), StrokeKind::Middle);
}

fn lanterns(fx: &Fx) {
    for i in 0..fx.count(16.0) {
        let depth = 0.4 + 0.6 * unit(i, 1);
        let p = fx.drift(i, Vec2::new(4.0, -18.0) * depth, 14.0, 60.0);
        let s = 10.0 + 12.0 * depth;
        let flicker = 0.85 + 0.15 * fx.twinkle(i, 9.0);
        let a = (0.4 + 0.6 * depth) * flicker;
        fx.glow(p, s * 4.0, rgb(255, 150, 60), 0.3 * a);
        let body: Vec<Pos2> = (0..24)
            .map(|j| {
                let th = j as f32 / 24.0 * TAU;
                let (c, sn) = (th.cos(), th.sin());
                p + Vec2::new(c.signum() * c.abs().powf(0.7) * s * 0.6, sn.signum() * sn.abs().powf(0.5) * s * 0.8)
            })
            .collect();
        fx.fan(p + Vec2::new(0.0, s * 0.3), &body, fx.col(rgb(255, 225, 140), 0.95 * a), fx.col(rgb(225, 85, 40), 0.9 * a));
        let cap = Vec2::new(s * 0.35, s * 0.08);
        fx.p.rect_filled(Rect::from_center_size(p - Vec2::new(0.0, s * 0.82), cap * 2.0), 1.0, fx.col(rgb(90, 40, 20), a));
        fx.p.rect_filled(Rect::from_center_size(p + Vec2::new(0.0, s * 0.82), cap * 2.0), 1.0, fx.col(rgb(90, 40, 20), a));
        fx.glow(p + Vec2::new(0.0, s * 0.45), s * 0.6, rgb(255, 240, 160), 0.8 * a);
    }
}

fn soap_bubbles(fx: &Fx) {
    for i in 0..fx.count(14.0) {
        let r = 14.0 + 26.0 * unit(i, 1);
        let p = fx.drift(i, Vec2::new(10.0, -20.0), 24.0, 60.0);
        let hue = unit(i, 2) + fx.t * 0.1;
        fx.radial(p, r, r, &[(0.0, CLEAR), (0.75, fx.add(rgb(180, 220, 255), 0.03)), (1.0, CLEAR)]);
        fx.soft_ring(p, r * 0.96, r * 0.14, 1.0, 0.0, TAU, |f| fx.add(hsv((hue + f).fract(), 0.6, 1.0), 0.55));
        fx.soft_ring(p, r * 0.72, r * 0.14, 1.0, PI * 1.08, PI * 0.38, |f| fx.add(Color32::WHITE, 0.6 * (f * PI).sin()));
        fx.glow(p + Vec2::new(-0.38, -0.42) * r, r * 0.22, Color32::WHITE, 0.6);
    }
}

fn sparks(fx: &Fx) {
    for i in 0..4u32 {
        let period = 1.6 + 0.8 * unit(i, 1);
        let (k, f) = fx.cycle(i, period);
        let s = seed(i, k);
        let a = fx.at(0.1 + 0.8 * unit(s, 1), 0.1 + 0.8 * unit(s, 2));
        let angle = unit(s, 3) * TAU;
        let b = a + Vec2::new(angle.cos(), angle.sin()) * (80.0 + 140.0 * unit(s, 4));
        if f < 0.25 {
            let intensity = (1.0 - f / 0.25) * if (fx.t * 30.0) as u32 % 2 == 0 { 1.0 } else { 0.6 };
            let pts = bolt(a, b, s * 7 + (fx.t * 30.0) as u32, 5, (b - a).length() * 0.25);
            fx.glow_line(&pts, 1.3, rgb(140, 200, 255), intensity);
            fx.glow(a, 26.0, rgb(140, 200, 255), 0.5 * intensity);
            fx.glow(b, 26.0, rgb(140, 200, 255), 0.5 * intensity);
        }
        let tt = f * period;
        for j in 0..16u32 {
            let js = s * 31 + j;
            let ang = unit(js, 5) * TAU;
            let vel = Vec2::new(ang.cos(), ang.sin()) * (80.0 + 160.0 * unit(js, 6));
            let gravity = Vec2::new(0.0, 260.0);
            let pos = b + vel * tt + gravity * tt * tt * 0.5;
            let alpha = (1.0 - tt * 1.4).max(0.0);
            if alpha > 0.0 {
                fx.streak(pos, pos - (vel + gravity * tt) * 0.03, 1.6, fx.add(rgb(255, 230, 160), alpha));
            }
        }
    }
}

fn feathers(fx: &Fx) {
    for i in 0..fx.count(12.0) {
        let depth = 0.5 + 0.5 * unit(i, 1);
        let phase = fx.t * (0.7 + 0.3 * unit(i, 2)) + unit(i, 3) * TAU;
        let swing = phase.sin();
        let p = fx.drift(i, Vec2::new(4.0, 22.0) * depth, 0.0, 50.0)
            + Vec2::new(swing * 38.0, -phase.cos().abs() * 6.0);
        let angle = -PI / 2.0 + 0.3 + swing * 0.6;
        let s = (16.0 + 12.0 * unit(i, 4)) * depth;
        let a = 0.55 + 0.4 * depth;
        let n = 14;
        let mut outline = Vec::with_capacity(n * 2);
        for j in 0..=n {
            let f = j as f32 / n as f32;
            let half = s * 0.24 * (f * PI).sin().powf(0.7) * (0.8 + 0.4 * f);
            outline.push(p + rot(Vec2::new(-s + 2.0 * s * f, half), angle));
        }
        for j in (0..=n).rev() {
            let f = j as f32 / n as f32;
            let half = s * 0.2 * (f * PI).sin().powf(0.7) * (0.8 + 0.4 * f);
            outline.push(p + rot(Vec2::new(-s + 2.0 * s * f, -half), angle));
        }
        fx.fan(p, &outline, fx.col(Color32::WHITE, 0.85 * a), fx.col(rgb(220, 225, 240), 0.5 * a));
        for j in 1..9 {
            let f = j as f32 / 9.0;
            let x = -s + 2.0 * s * f;
            for sgn in [-1.0_f32, 1.0] {
                let half = s * 0.22 * (f * PI).sin().powf(0.7);
                fx.p.line_segment(
                    [p + rot(Vec2::new(x, 0.0), angle), p + rot(Vec2::new(x + s * 0.2, sgn * half), angle)],
                    Stroke::new(0.6_f32, fx.col(rgb(185, 190, 210), 0.45 * a)),
                );
            }
        }
        fx.p.line_segment(
            [p + rot(Vec2::new(-s * 1.2, 0.0), angle), p + rot(Vec2::new(s, 0.0), angle)],
            Stroke::new(1.2_f32, fx.col(rgb(205, 205, 215), 0.9 * a)),
        );
    }
}

fn fireworks(fx: &Fx) {
    for i in 0..5u32 {
        let period = 2.6 + 1.2 * unit(i, 1);
        let (k, f) = fx.cycle(i, period);
        let s = seed(i, k);
        let launch = 0.28;
        let origin_x = fx.r.left() + fx.w() * (0.15 + 0.7 * unit(s, 1));
        let apex = Pos2::new(origin_x + (unit(s, 4) - 0.5) * 60.0, fx.r.top() + fx.h() * (0.15 + 0.3 * unit(s, 2)));
        let color = hsv(unit(s, 3), 0.7, 1.0);
        let color2 = hsv((unit(s, 3) + 0.12).fract(), 0.5, 1.0);
        if f < launch {
            let lf = f / launch;
            let ease = 1.0 - (1.0 - lf).powi(2);
            let start = Pos2::new(origin_x, fx.r.bottom() + 10.0);
            let pos = start + (apex - start) * ease;
            fx.streak(pos, pos + (start - apex).normalized() * 40.0, 2.0, fx.add(rgb(255, 220, 170), 0.7));
            fx.glow(pos, 8.0, rgb(255, 220, 170), 0.6);
            continue;
        }
        let bf = (f - launch) / (1.0 - launch);
        let tt = bf * period * (1.0 - launch);
        fx.glow(apex, 110.0, color, 0.45 * (1.0 - bf * 4.0).max(0.0));
        for j in 0..64u32 {
            let js = s * 67 + j;
            let ang = j as f32 / 64.0 * TAU + unit(js, 1) * 0.1;
            let speed = (90.0 + 40.0 * unit(s, 5)) * (0.75 + 0.25 * unit(js, 2));
            let dir = Vec2::new(ang.cos(), ang.sin());
            let dist = speed * (1.0 - (-1.6 * tt).exp()) / 1.6;
            let drop = 30.0 * tt * tt;
            let pos = apex + dir * dist + Vec2::new(0.0, drop);
            let mut alpha = (1.0 - bf).powf(1.3);
            if bf > 0.6 {
                alpha *= ((tt * 40.0 + j as f32).sin() * 0.5 + 0.5).max(0.2);
            }
            let c = if j % 2 == 0 { color } else { color2 };
            let vel = dir * speed * (-1.6 * tt).exp() + Vec2::new(0.0, 60.0 * tt);
            fx.streak(pos, pos - vel * 0.12, 1.8, fx.add(c, alpha));
            fx.glow(pos, 5.0, c, 0.4 * alpha);
        }
    }
}

fn tornado(fx: &Fx) {
    let dust = rgb(150, 140, 125);
    let base_x = fx.r.center().x + (fx.t * 0.3).sin() * fx.w() * 0.15;
    let height = fx.h() * 0.95;
    fx.blob(Pos2::new(base_x, fx.r.bottom()), 140.0, 50.0, fx.col(dust, 0.3));
    let layers = 40u32;
    for j in 0..layers {
        let f = j as f32 / (layers - 1) as f32;
        let y = fx.r.bottom() - f * height;
        let x = base_x + (f * 3.0 + fx.t * 1.1).sin() * 30.0 * f + (fx.t * 0.3).sin() * f * 40.0;
        let radius = 10.0 + f.powf(1.6) * fx.w() * 0.18;
        let c = Pos2::new(x, y);
        fx.soft_ring(c, radius, 10.0 + 16.0 * f, 0.22, 0.0, TAU, |_| fx.col(dust, 0.08 + 0.06 * f));
        for s in 0..3 {
            let a = fx.t * (4.0 - 2.0 * f) + s as f32 * 2.1 + j as f32 * 0.3;
            let pts: Vec<Pos2> = (0..6)
                .map(|q| {
                    let aa = a + q as f32 * 0.08;
                    c + Vec2::new(aa.cos() * radius, aa.sin() * radius * 0.22)
                })
                .collect();
            let front = a.sin() > 0.0;
            fx.p.add(Shape::line(pts, Stroke::new(1.4_f32, fx.col(rgb(205, 195, 180), if front { 0.35 } else { 0.12 }))));
        }
    }
    for i in 0..fx.count(40.0) {
        let f = unit(i, 1);
        let a = fx.t * (3.0 - f) + unit(i, 2) * TAU;
        let y = fx.r.bottom() - f * height;
        let x = base_x + (f * 3.0 + fx.t * 1.1).sin() * 30.0 * f + (fx.t * 0.3).sin() * f * 40.0;
        let radius = (14.0 + f.powf(1.6) * fx.w() * 0.18) * 1.15;
        let pos = Pos2::new(x + a.cos() * radius, y + a.sin() * radius * 0.22);
        let half = Vec2::new(2.0, 1.2);
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|(cx, cy)| pos + rot(Vec2::new(half.x * cx, half.y * cy), a * 2.0));
        fx.p.add(Shape::convex_polygon(corners.to_vec(), fx.col(rgb(90, 70, 50), 0.8), Stroke::NONE));
    }
}

fn sandstorm(fx: &Fx) {
    fx.vgrad(fx.r, fx.col(rgb(200, 150, 80), 0.12), fx.col(rgb(180, 120, 60), 0.26));
    for i in 0..fx.count(14.0) {
        let p = fx.drift(i + 200, Vec2::new(160.0, 10.0), 30.0, 200.0);
        let r = 120.0 + 120.0 * unit(i + 200, 1);
        fx.blob(p, r, r * 0.5, fx.col(rgb(215, 170, 110), 0.12));
    }
    for i in 0..fx.count(220.0) {
        let depth = unit(i, 1);
        let v = Vec2::new(380.0, 30.0) * (0.5 + depth);
        let p = fx.drift(i, v, 10.0, 40.0);
        fx.streak(p, p - v.normalized() * (6.0 + 14.0 * depth), 0.8 + 1.2 * depth, fx.add(rgb(240, 205, 145), 0.25 + 0.3 * depth));
    }
}

fn fog(fx: &Fx) {
    fx.vgrad(
        Rect::from_min_max(Pos2::new(fx.r.left(), fx.r.center().y), fx.r.right_bottom()),
        CLEAR,
        fx.col(rgb(215, 220, 230), 0.18),
    );
    for layer in 0..3u32 {
        let speed = (8.0 + 6.0 * layer as f32) * if layer % 2 == 0 { 1.0 } else { -1.0 };
        for j in 0..8u32 {
            let i = layer * 8 + j;
            let r = 120.0 + 140.0 * unit(i, 1);
            let span = fx.w() + r * 2.0;
            let x = fx.r.left() - r + (unit(i, 2) * span + fx.t * speed).rem_euclid(span);
            let y = fx.r.top() + fx.h() * (0.4 + 0.55 * unit(i, 3));
            fx.blob(Pos2::new(x, y), r, r * 0.45, fx.col(rgb(220, 225, 235), 0.09));
        }
    }
}

fn rainbow(fx: &Fx) {
    let colors = [
        rgb(255, 60, 60),
        rgb(255, 150, 40),
        rgb(255, 230, 60),
        rgb(80, 220, 90),
        rgb(60, 170, 255),
        rgb(90, 90, 230),
        rgb(170, 80, 220),
    ];
    let c = Pos2::new(fx.r.center().x, fx.r.bottom() + fx.h() * 0.25);
    let outer = (fx.w() * 0.45).min(fx.h());
    let band = outer * 0.022;
    for (idx, &color) in colors.iter().enumerate() {
        let r = outer - idx as f32 * band;
        fx.soft_ring(c, r, band * 2.0, 1.0, PI, PI, |f| {
            let shimmer = 0.85 + 0.15 * (f * 20.0 - fx.t * 2.0).sin();
            fx.add(color, 0.32 * (f * PI).sin().powf(0.8) * shimmer)
        });
    }
    fx.soft_ring(c, outer - band * 9.0, band * 4.0, 1.0, PI, PI, |f| fx.add(Color32::WHITE, 0.06 * (f * PI).sin()));
}

fn shimmer(fx: &Fx) {
    let along = Vec2::new(1.0, 0.5).normalized();
    let across = Vec2::new(-along.y, along.x);
    let c = fx.r.center();
    let reach = fx.w().hypot(fx.h());
    let spacing = 90.0;
    let width = 40.0;
    let offset = (fx.t * 40.0).rem_euclid(spacing);
    let count = (reach / spacing) as i32 + 2;
    for s in -count..=count {
        let d = s as f32 * spacing + offset;
        let hue = ((s as f32 * 0.13 + fx.t * 0.05).rem_euclid(1.0)).fract();
        let color = fx.add(hsv(hue, 0.6, 1.0), 0.12);
        let mid = c + along * d;
        let l = across * reach;
        let h = along * width * 0.5;
        fx.quad([mid - l - h, mid + l - h, mid + l, mid - l], [CLEAR, CLEAR, color, color]);
        fx.quad([mid - l, mid + l, mid + l + h, mid - l + h], [color, color, CLEAR, CLEAR]);
    }
    for i in 0..fx.count(20.0) {
        let (k, f) = fx.cycle(i, 1.5 + unit(i, 1));
        let s = seed(i, k);
        fx.sparkle(fx.at(unit(s, 1), unit(s, 2)), 8.0, hsv(unit(s, 3), 0.4, 1.0), (f * PI).sin() * 0.8, 0.0);
    }
}

fn pixels(fx: &Fx) {
    let palette = [rgb(255, 90, 170), rgb(60, 230, 255), rgb(255, 230, 70), rgb(110, 255, 120), rgb(170, 100, 255)];
    let grid = 4.0;
    let snap = |p: Pos2| Pos2::new((p.x / grid).round() * grid, (p.y / grid).round() * grid);
    for i in 0..fx.count(46.0) {
        let p = fx.drift(i, Vec2::new(0.0, -30.0), 0.0, 40.0);
        let size = if unit(i, 1) > 0.6 { 8.0 } else { 4.0 };
        let color = pick(&palette, i);
        let blink = if (fx.t * 6.0 + unit(i, 2) * 6.0) as u32 % 5 == 0 { 0.5 } else { 1.0 };
        fx.glow(p, size * 2.5, color, 0.15);
        for j in 0..5 {
            let s = (size - j as f32).max(2.0);
            let q = snap(p + Vec2::new(0.0, j as f32 * size * 1.5));
            fx.p.rect_filled(Rect::from_center_size(q, Vec2::splat(s)), 0.0, fx.col(color, blink * (0.9 - j as f32 * 0.18)));
        }
    }
}

fn snowstorm(fx: &Fx) {
    for i in 0..fx.count(6.0) {
        let p = fx.drift(i + 800, Vec2::new(220.0, 60.0), 40.0, 250.0);
        fx.blob(p, 220.0, 90.0, fx.col(Color32::WHITE, 0.07));
    }
    for i in 0..fx.count(260.0) {
        let depth = unit(i, 1);
        let wind = 0.8 + 0.4 * unit(i, 2);
        let v = Vec2::new(260.0 * wind, 140.0) * (0.5 + depth);
        let p = fx.drift(i, v, 8.0, 40.0);
        fx.streak(p, p - v.normalized() * (4.0 + 14.0 * depth), 1.0 + 2.0 * depth, fx.add(Color32::WHITE, 0.25 + 0.5 * depth));
        if depth > 0.8 {
            fx.glow(p, 6.0, Color32::WHITE, 0.3);
        }
    }
}

fn coins(fx: &Fx) {
    for i in 0..fx.count(22.0) {
        let depth = 0.5 + 0.5 * unit(i, 1);
        let p = fx.drift(i, Vec2::new(0.0, 80.0) * depth, 10.0, 30.0);
        let r = 7.0 + 7.0 * depth;
        let spin = (fx.t * (3.0 + 3.0 * unit(i, 2)) + unit(i, 3) * TAU).cos();
        let wx = r * spin.abs().max(0.08);
        let thick = r * 0.2 * (1.0 - spin.abs());
        let a = 0.6 + 0.35 * depth;
        let rim = ellipse(p + Vec2::new(thick * spin.signum(), 0.0), wx, r, 0.0, 20);
        fx.fan(p, &rim, fx.col(rgb(170, 110, 20), a), fx.col(rgb(140, 90, 15), a));
        let face = ellipse(p, wx, r, 0.0, 20);
        fx.fan(p + Vec2::new(-wx * 0.25, -r * 0.3), &face, fx.col(rgb(255, 240, 150), a), fx.col(rgb(225, 165, 40), a));
        let inner = ellipse(p, wx * 0.7, r * 0.7, 0.0, 20);
        fx.p.add(Shape::closed_line(inner, Stroke::new(1.0_f32, fx.col(rgb(190, 125, 25), a))));
        let shine = spin.abs().powi(12);
        if shine > 0.05 {
            fx.sparkle(p + Vec2::new(-wx * 0.3, -r * 0.4), 7.0, rgb(255, 245, 200), shine, 0.0);
        }
    }
}

fn notes(fx: &Fx) {
    for i in 0..fx.count(16.0) {
        let p = fx.drift(i, Vec2::new(6.0, -26.0), 20.0, 40.0);
        let s = 9.0 + 8.0 * unit(i, 1);
        let color = hsv((0.5 + 0.45 * unit(i, 2)).fract(), 0.5, 1.0);
        let tilt = (fx.t + unit(i, 3) * TAU).sin() * 0.25;
        let at = |v: Vec2| p + rot(v * s, tilt);
        let a = 0.9;
        fx.glow(p, s * 2.6, color, 0.2);
        let fill = fx.col(color, a);
        let stem = Stroke::new(s * 0.12, fill);
        let head = |c: Vec2, hollow: bool| {
            let pts = ellipse(at(c), s * 0.42, s * 0.3, tilt - 0.35, 16);
            if hollow {
                fx.p.add(Shape::closed_line(pts, Stroke::new(s * 0.12, fill)));
            } else {
                fx.fan(at(c), &pts, fx.col(mix(color, Color32::WHITE, 0.5), a), fill);
            }
        };
        match i % 3 {
            0 => {
                head(Vec2::ZERO, false);
                fx.p.line_segment([at(Vec2::new(0.36, -0.1)), at(Vec2::new(0.36, -2.2))], stem);
                let flag: Vec<Pos2> = (0..8)
                    .map(|q| {
                        let f = q as f32 / 7.0;
                        at(Vec2::new(0.36 + 0.55 * (f * PI * 0.8).sin(), -2.2 + f * 1.3))
                    })
                    .collect();
                fx.p.add(Shape::line(flag, stem));
            }
            1 => {
                head(Vec2::ZERO, false);
                head(Vec2::new(1.4, -0.25), false);
                fx.p.line_segment([at(Vec2::new(0.36, -0.1)), at(Vec2::new(0.36, -2.2))], stem);
                fx.p.line_segment([at(Vec2::new(1.76, -0.35)), at(Vec2::new(1.76, -2.45))], stem);
                fx.p.add(Shape::convex_polygon(
                    vec![at(Vec2::new(0.3, -2.2)), at(Vec2::new(1.82, -2.45)), at(Vec2::new(1.82, -2.1)), at(Vec2::new(0.3, -1.85))],
                    fill,
                    Stroke::NONE,
                ));
            }
            _ => {
                head(Vec2::ZERO, true);
                fx.p.line_segment([at(Vec2::new(0.4, -0.1)), at(Vec2::new(0.4, -2.2))], stem);
            }
        }
    }
}

fn spells(fx: &Fx) {
    for i in 0..3u32 {
        let (k, f) = fx.cycle(i, 9.0);
        let s = seed(i, k);
        let c = fx.at(0.2 + 0.6 * unit(s, 1), 0.25 + 0.5 * unit(s, 2));
        let env = (f * PI).sin().powf(0.7);
        let r = fx.min_side() * (0.12 + 0.08 * unit(s, 3)) * (0.9 + 0.1 * env);
        let color = mix(rgb(170, 110, 255), rgb(90, 220, 255), unit(s, 4));
        let line = |w: f32, a: f32| Stroke::new(w, fx.add(color, a * env));
        fx.glow(c, r * 1.6, color, 0.18 * env);
        fx.soft_ring(c, r, 5.0, 1.0, 0.0, TAU, |_| fx.add(color, 0.6 * env));
        fx.p.circle_stroke(c, r * 0.86, line(1.0, 0.7));
        fx.p.circle_stroke(c, r * 0.5, line(1.2, 0.7));
        let outer_turn = fx.t * 0.3;
        for rune in 0..16 {
            let a = outer_turn + rune as f32 / 16.0 * TAU;
            let dir = Vec2::new(a.cos(), a.sin());
            let side = Vec2::new(-dir.y, dir.x);
            let mid = c + dir * r * 0.93;
            fx.p.line_segment([mid - dir * r * 0.045, mid + dir * r * 0.045], line(1.2, 0.8));
            let serif = if rune % 2 == 0 { side } else { -side };
            fx.p.line_segment([mid + dir * r * 0.045, mid + dir * r * 0.045 + serif * r * 0.04], line(1.0, 0.8));
        }
        let inner_turn = -fx.t * 0.2;
        for tri in 0..2 {
            let pts: Vec<Pos2> = (0..3)
                .map(|v| {
                    let a = inner_turn + tri as f32 * PI / 3.0 + v as f32 / 3.0 * TAU;
                    c + Vec2::new(a.cos(), a.sin()) * r * 0.84
                })
                .collect();
            fx.p.add(Shape::closed_line(pts, line(1.5, 0.75)));
        }
        for dot in 0..6 {
            let a = fx.t * 0.8 + dot as f32 / 6.0 * TAU;
            fx.sparkle(c + Vec2::new(a.cos(), a.sin()) * r * 0.5, 5.0, color, env, a);
        }
        fx.glow(c, r * 0.35, mix(color, Color32::WHITE, 0.5), 0.5 * env);
    }
}

/// Height of a slow two-octave wave at `f` across the rect.
fn wave_top(fx: &Fx, f: f32, base: f32, amplitude: f32, phase: f32) -> f32 {
    fx.r.top()
        + fx.h() * base
        + (f * 5.0 + fx.t * 0.2 + phase).sin() * amplitude
        + (f * 11.0 - fx.t * 0.13 + phase).sin() * amplitude * 0.4
}

/// A glowing horizontal band whose crest follows a slow wave and fades toward the bottom.
fn wave_band(fx: &Fx, base: f32, amplitude: f32, phase: f32, color: Color32, alpha: f32) {
    let n = 64u32;
    let glow_depth = fx.h() * 0.09;
    let mut m = Mesh::default();
    for s in 0..=n {
        let f = s as f32 / n as f32;
        let x = fx.r.left() + f * fx.w();
        let top = wave_top(fx, f, base, amplitude, phase);
        m.colored_vertex(Pos2::new(x, top - glow_depth * 0.3), CLEAR);
        m.colored_vertex(Pos2::new(x, top + glow_depth * 0.2), fx.add(color, alpha));
        m.colored_vertex(Pos2::new(x, fx.r.bottom()), fx.add(color, alpha * 0.3));
    }
    for s in 0..n {
        let a = s * 3;
        let b = a + 3;
        m.add_triangle(a, a + 1, b);
        m.add_triangle(a + 1, b + 1, b);
        m.add_triangle(a + 1, a + 2, b + 1);
        m.add_triangle(a + 2, b + 2, b + 1);
    }
    fx.mesh(m);
}

fn moon_glow(fx: &Fx) {
    fx.backdrop_stars(70.0);
    let moon = fx.at(0.76, 0.24);
    let r = fx.min_side() * 0.075;
    fx.glow(moon, r * 8.0, rgb(110, 140, 220), 0.16);
    fx.glow(moon, r * 3.2, rgb(225, 232, 255), 0.32);
    fx.soft_ring(moon, r * 4.4, r * 1.1, 1.0, 0.0, TAU, |_| fx.add(rgb(170, 190, 240), 0.07));
    fx.radial(
        moon,
        r,
        r,
        &[
            (0.0, fx.col(rgb(252, 252, 255), 0.96)),
            (0.7, fx.col(rgb(234, 238, 250), 0.94)),
            (1.0, fx.col(rgb(200, 208, 232), 0.9)),
        ],
    );
    for (dx, dy, s) in [(-0.3, -0.2, 0.3), (0.22, 0.25, 0.24), (0.32, -0.3, 0.15), (-0.12, 0.38, 0.13)] {
        fx.blob(moon + Vec2::new(dx, dy) * r, r * s, r * s, fx.col(rgb(165, 174, 205), 0.5));
    }
    for i in 0..5u32 {
        let depth = 0.5 + 0.5 * unit(i, 1);
        let p = fx.drift(i + 40, Vec2::new(6.0 * depth, 0.0), 0.0, fx.w() * 0.3);
        let base = Pos2::new(p.x, fx.r.top() + fx.h() * (0.16 + 0.62 * unit(i, 5)));
        let lit = (1.0 - base.distance(moon) / (fx.w() * 0.6)).clamp(0.0, 1.0);
        let tint = mix(rgb(70, 76, 110), rgb(200, 210, 240), lit);
        for j in 0..5u32 {
            let k = i * 7 + j;
            let off = Vec2::new(
                (unit(k, 2) - 0.5) * fx.w() * 0.22,
                (unit(k, 3) - 0.5) * fx.h() * 0.05,
            );
            let rx = fx.w() * (0.07 + 0.06 * unit(k, 4)) * depth;
            fx.blob(base + off, rx, rx * 0.35, fx.col(tint, 0.14 + 0.12 * lit));
        }
    }
}

fn sun_rays(fx: &Fx) {
    let src = fx.at(0.18, -0.12);
    let warm = rgb(255, 222, 160);
    fx.glow(src, fx.min_side() * 0.8, rgb(255, 180, 100), 0.2);
    fx.glow(src, fx.min_side() * 0.3, rgb(255, 245, 220), 0.4);
    let len = fx.w().hypot(fx.h()) * 1.1;
    let dir = |angle: f32| Vec2::new(angle.cos(), angle.sin());
    let rays = 11u32;
    for i in 0..rays {
        let angle = 0.25
            + 1.5 * (i as f32 + unit(i, 1) * 0.6) / rays as f32
            + (fx.t * 0.05 + unit(i, 2) * TAU).sin() * 0.025;
        let spread = 0.02 + 0.035 * unit(i, 3);
        let shimmer = 0.5 + 0.5 * (fx.t * (0.2 + 0.2 * unit(i, 4)) + unit(i, 5) * TAU).sin();
        let a = (0.05 + 0.09 * shimmer) * (0.6 + 0.4 * unit(i, 6));
        let l = len * (0.7 + 0.3 * unit(i, 7));
        for (widen, alpha) in [(1.8, a * 0.35), (1.0, a)] {
            let s = spread * widen;
            fx.quad(
                [
                    src + dir(angle - s) * 10.0,
                    src + dir(angle + s) * 10.0,
                    src + dir(angle + s) * l,
                    src + dir(angle - s) * l,
                ],
                [fx.add(warm, alpha), fx.add(warm, alpha), CLEAR, CLEAR],
            );
        }
    }
    for i in 0..fx.count(50.0) {
        let p = fx.drift(i, Vec2::new(4.0, 5.0), 14.0, 10.0);
        let tw = fx.twinkle(i, 0.9).powi(3);
        fx.glow(p, 5.0, warm, 0.18 + 0.3 * tw);
        fx.p.circle_filled(p, 0.9, fx.add(rgb(255, 250, 235), 0.5 + 0.5 * tw));
    }
}

fn drifting_mist(fx: &Fx) {
    let haze = Rect::from_min_max(fx.at(0.0, 0.55), fx.r.right_bottom());
    fx.vgrad(haze, CLEAR, fx.col(rgb(150, 165, 200), 0.08));
    for layer in 0..3u32 {
        let l = layer as f32;
        let tint = mix(rgb(120, 135, 175), rgb(215, 222, 240), l / 2.0);
        for bank in 0..4u32 {
            let id = layer * 10 + bank;
            let p = fx.drift(id, Vec2::new(5.0 + 7.0 * l, 0.0), 0.0, fx.w() * 0.35);
            let y = fx.r.top()
                + fx.h() * (0.35 + 0.18 * l + 0.12 * unit(id, 4))
                + (fx.t * 0.2 + unit(id, 5) * TAU).sin() * fx.h() * 0.01;
            for puff in 0..7u32 {
                let k = id * 13 + puff;
                let off = Vec2::new(
                    (puff as f32 / 6.0 - 0.5) * fx.w() * 0.38 + (unit(k, 1) - 0.5) * 30.0,
                    (unit(k, 2) - 0.5) * fx.h() * 0.05,
                );
                let swell = 1.0 + 0.15 * (fx.t * 0.3 + unit(k, 3) * TAU).sin();
                let rx = fx.w() * (0.06 + 0.05 * unit(k, 4)) * swell;
                fx.blob(Pos2::new(p.x, y) + off, rx, rx * 0.45, fx.col(tint, 0.045 + 0.02 * l));
            }
        }
    }
}

fn bokeh_lights(fx: &Fx) {
    let palette = [
        rgb(255, 176, 92),
        rgb(255, 120, 150),
        rgb(110, 210, 255),
        rgb(190, 140, 255),
        rgb(255, 220, 140),
        rgb(120, 240, 200),
    ];
    for i in 0..fx.count(30.0) {
        let depth = unit(i, 1);
        let p = fx.drift(i, Vec2::new(5.0 + 6.0 * depth, -2.0 - 3.0 * depth), 14.0, 80.0);
        let r = 10.0 + 38.0 * (1.0 - depth).powf(1.5) + 6.0 * unit(i, 5);
        let pulse = 0.65 + 0.35 * fx.twinkle(i, 0.3);
        let c = pick(&palette, i);
        let a = (0.18 + 0.2 * depth) * pulse;
        fx.glow(p, r * 1.8, c, a * 0.25);
        fx.radial(
            p,
            r,
            r,
            &[
                (0.0, fx.add(c, a * 0.55)),
                (0.75, fx.add(c, a * 0.7)),
                (0.92, fx.add(mix(c, Color32::WHITE, 0.3), a)),
                (1.0, CLEAR),
            ],
        );
    }
}

fn light_leaks(fx: &Fx) {
    let colors = [rgb(255, 120, 40), rgb(255, 70, 110), rgb(255, 180, 70)];
    let corners = [(-0.05, -0.05), (1.05, -0.05), (-0.05, 1.05), (1.05, 1.05)];
    for i in 0..3u32 {
        let (k, phase) = fx.cycle(i, 11.0 + 3.0 * unit(i, 9));
        let s = seed(i, k);
        let fade = (phase * PI).sin().powf(0.5);
        let (cx, cy) = corners[(s % 4) as usize];
        let slide = (phase - 0.5) * 0.3;
        let along = if unit(s, 2) > 0.5 { (slide, 0.0) } else { (0.0, slide) };
        let center = fx.at(cx + along.0, cy + along.1);
        let color = pick(&colors, s);
        fx.radial(
            center,
            fx.w() * 0.55,
            fx.h() * 0.6,
            &[
                (0.0, fx.add(mix(color, Color32::WHITE, 0.4), 0.55 * fade)),
                (0.35, fx.add(color, 0.28 * fade)),
                (1.0, CLEAR),
            ],
        );
        let hot = center + (fx.r.center() - center) * 0.25;
        fx.glow(hot, fx.min_side() * 0.25, rgb(255, 230, 190), 0.2 * fade);
    }
}

fn dust_motes(fx: &Fx) {
    let warm = rgb(255, 236, 200);
    let left_top = 0.6 + 0.04 * (fx.t * 0.07).sin();
    let edges = |v: f32, widen: f32| {
        let left = left_top - 0.35 * v - 0.04 * widen;
        let right = left_top + 0.16 - 0.17 * v + 0.04 * widen;
        (left, right)
    };
    for (widen, a) in [(2.0, 0.04), (1.0, 0.06), (0.0, 0.08)] {
        let (tl, tr) = edges(0.0, widen);
        let (bl, br) = edges(1.0, widen);
        fx.quad(
            [fx.at(tl, 0.0), fx.at(tr, 0.0), fx.at(br, 1.0), fx.at(bl, 1.0)],
            [fx.add(warm, a), fx.add(warm, a), fx.add(warm, a * 0.2), fx.add(warm, a * 0.2)],
        );
    }
    for i in 0..fx.count(90.0) {
        let base = fx.drift(i, Vec2::new(3.0 + 4.0 * unit(i, 1), -2.0), 6.0, 12.0);
        let p = base
            + Vec2::new(
                (fx.t * (0.7 + unit(i, 2)) + unit(i, 3) * TAU).sin() * 4.0,
                (fx.t * (0.5 + unit(i, 4)) + unit(i, 5) * TAU).cos() * 3.0,
            );
        let u = (p.x - fx.r.left()) / fx.w();
        let v = (p.y - fx.r.top()) / fx.h();
        let (left, right) = edges(v, 0.5);
        let inside = ((u - left).min(right - u) / 0.04).clamp(0.0, 1.0);
        let catch = fx.twinkle(i, 0.7).powi(4);
        let a = 0.12 + inside * (0.45 + 0.4 * catch);
        fx.p.circle_filled(p, 0.6 + 1.1 * unit(i, 7), fx.add(warm, a));
        if inside > 0.0 {
            fx.glow(p, 5.0, warm, 0.25 * inside * (0.4 + 0.6 * catch));
        }
    }
}

fn candle_flicker(fx: &Fx) {
    let amber = rgb(255, 160, 60);
    let flick = |i: u32| {
        let t = fx.t + unit(i, 1) * 50.0;
        0.78 + 0.12 * (t * 7.3).sin() + 0.07 * (t * 13.1 + 1.0).sin() + 0.03 * (t * 29.7).sin()
    };
    fx.vignette(fx.col(rgb(20, 8, 0), 0.35));
    let band = Rect::from_min_max(fx.at(0.0, 0.35), fx.r.right_bottom());
    fx.vgrad(band, CLEAR, fx.add(amber, 0.14 * flick(99)));
    for i in 0..6u32 {
        let x = 0.1 + 0.8 * (i as f32 + 0.5 * unit(i, 2)) / 6.0;
        let depth = 0.45 + 0.55 * unit(i, 3);
        let f = flick(i);
        let sway = (fx.t * (1.5 + unit(i, 4)) + unit(i, 5) * TAU).sin() * 1.5 * depth;
        let p = fx.at(x, 0.74 + 0.14 * depth) + Vec2::new(sway, 0.0);
        let s = fx.min_side() * 0.05 * depth;
        fx.glow(p, s * 9.0, amber, 0.24 * f);
        fx.glow(p, s * 2.6, rgb(255, 200, 120), 0.5 * f);
        fx.p.rect_filled(
            Rect::from_min_max(p + Vec2::new(-s * 0.28, s * 0.55), p + Vec2::new(s * 0.28, s * 3.0)),
            s * 0.08,
            fx.col(rgb(245, 225, 195), 0.55),
        );
        let height = s * (1.3 + 0.2 * f);
        let flame: Vec<Pos2> = (0..20)
            .map(|j| {
                let th = j as f32 / 20.0 * TAU;
                let width = 0.35 + 0.65 * (1.0 - th.cos()) * 0.5;
                let y = if th.cos() > 0.0 { -th.cos() * height } else { -th.cos() * s * 0.4 };
                p + Vec2::new(th.sin() * s * 0.42 * width + sway * 0.3 * (1.0 - th.cos()), y)
            })
            .collect();
        fx.fan(p, &flame, fx.add(rgb(255, 250, 225), 0.95 * f), fx.add(rgb(255, 150, 50), 0.4 * f));
    }
}

fn ocean_caustics(fx: &Fx) {
    let teal = rgb(110, 225, 255);
    fx.vgrad(fx.r, fx.add(rgb(40, 140, 190), 0.12), CLEAR);
    let reach = fx.w().hypot(fx.h());
    let center = fx.r.center();
    for family in 0..2u32 {
        let angle = if family == 0 { 0.5_f32 } else { -0.6_f32 };
        let along = Vec2::new(angle.cos(), angle.sin());
        let across = Vec2::new(-along.y, along.x);
        let lines = 12u32;
        for l in 0..lines {
            let lf = l as f32;
            let offset = (lf / (lines - 1) as f32 - 0.5) * reach * 1.1;
            let pts: Vec<Pos2> = (0..=40)
                .map(|s| {
                    let u = (s as f32 / 40.0 - 0.5) * reach * 1.2;
                    let warp = (u * 0.018 + fx.t * 0.6 + lf * 1.7 + family as f32).sin() * 14.0
                        + (u * 0.041 - fx.t * 0.45 + lf).sin() * 7.0;
                    center + along * u + across * (offset + warp)
                })
                .collect();
            let a = 0.12 + 0.08 * (fx.t * 0.5 + lf * 0.9).sin();
            fx.glow_line(&pts, 1.2, teal, a);
        }
    }
}

fn polar_haze(fx: &Fx) {
    fx.backdrop_stars(50.0);
    let sky = Rect::from_min_max(fx.at(0.0, 0.4), fx.r.right_bottom());
    fx.vgrad(sky, CLEAR, fx.add(rgb(120, 70, 170), 0.18));
    let shift = 0.5 + 0.5 * (fx.t * 0.05).sin();
    let layers = [
        (0.58, rgb(90, 200, 190)),
        (0.68, rgb(130, 120, 230)),
        (0.78, rgb(230, 120, 180)),
    ];
    for (n, &(base, c)) in layers.iter().enumerate() {
        let color = mix(c, rgb(90, 220, 170), shift * 0.3);
        wave_band(fx, base, fx.h() * 0.035, n as f32 * 1.7, color, 0.16);
    }
    for i in 0..6u32 {
        let p = fx.drift(i + 70, Vec2::new(8.0, 0.0), 0.0, fx.w() * 0.3);
        let y = fx.r.top() + fx.h() * (0.62 + 0.25 * unit(i, 3));
        fx.blob(Pos2::new(p.x, y), fx.w() * 0.25, fx.h() * 0.04, fx.col(rgb(220, 200, 240), 0.06));
    }
}

fn twinkling_night_sky(fx: &Fx) {
    let drift = fx.t * 0.5;
    let wrap = |x: f32| fx.r.left() + (x - fx.r.left() + drift).rem_euclid(fx.w());
    let start = fx.at(-0.1, 0.9);
    let end = fx.at(1.1, 0.05);
    let along = end - start;
    let across = Vec2::new(-along.y, along.x).normalized();
    for i in 0..12u32 {
        let f = (i as f32 + 0.5) / 12.0;
        let p = start + along * f + across * (unit(i, 1) - 0.5) * fx.h() * 0.12;
        fx.blob(
            Pos2::new(wrap(p.x), p.y),
            fx.w() * 0.14,
            fx.h() * 0.1,
            fx.col(rgb(130, 120, 200), 0.07),
        );
    }
    for i in 0..fx.count(260.0) {
        let f = unit(i + 500, 1);
        let spread = (unit(i + 500, 2) - 0.5).powi(3) * 4.0;
        let p = start + along * f + across * spread * fx.h() * 0.12;
        fx.p.circle_filled(
            Pos2::new(wrap(p.x), p.y),
            0.5 + 0.4 * unit(i + 500, 3),
            fx.add(rgb(215, 220, 255), 0.35 + 0.3 * fx.twinkle(i + 500, 1.3)),
        );
    }
    let palette = [rgb(200, 215, 255), rgb(255, 235, 210), rgb(255, 210, 190), rgb(220, 230, 255)];
    for i in 0..fx.count(140.0) {
        let p = Pos2::new(wrap(fx.at(unit(i, 1), 0.0).x), fx.r.top() + unit(i, 2) * fx.h());
        let tw = 0.25 + 0.75 * fx.twinkle(i, 1.1);
        let c = pick(&palette, i);
        if unit(i, 3) > 0.93 {
            fx.sparkle(p, 7.0 + 4.0 * unit(i, 4), c, tw, PI / 4.0);
        } else {
            fx.p.circle_filled(p, 0.5 + unit(i, 4) * 0.8, fx.add(c, 0.75 * tw));
        }
    }
}

fn slow_comet(fx: &Fx) {
    fx.backdrop_stars(80.0);
    let (k, phase) = fx.cycle(0, 18.0);
    let s = seed(3, k);
    let start = fx.at(-0.15, 0.1 + 0.25 * unit(s, 1));
    let end = fx.at(1.15, 0.45 + 0.3 * unit(s, 2));
    let ctrl = fx.at(0.5, 0.2 * unit(s, 3));
    let bez = |t: f32| {
        let u = 1.0 - t;
        Pos2::new(
            u * u * start.x + 2.0 * u * t * ctrl.x + t * t * end.x,
            u * u * start.y + 2.0 * u * t * ctrl.y + t * t * end.y,
        )
    };
    let fade = (phase * PI).sin().powf(0.35);
    let head = bez(phase);
    let motion = (bez(phase + 0.01) - bez(phase - 0.01)).normalized();
    let bend = Vec2::new(-motion.y, motion.x);
    let warm = rgb(255, 236, 205);
    let ice = rgb(130, 190, 255);
    for j in 0..40u32 {
        let back = j as f32 / 40.0;
        let p = bez(phase - back * 0.22) + bend * back * back * 30.0;
        let a = (1.0 - back).powf(1.5) * 0.22 * fade;
        fx.glow(p, 6.0 + 18.0 * back, mix(warm, rgb(255, 190, 140), back), a);
    }
    let ion = rot(-motion, 0.22);
    let len = fx.w() * 0.32;
    fx.streak(head, head + ion * len, 2.5, fx.add(ice, 0.45 * fade));
    fx.streak(head, head + ion * len * 0.6, 7.0, fx.add(ice, 0.12 * fade));
    fx.glow(head, 28.0, rgb(170, 220, 255), 0.5 * fade);
    fx.glow(head, 8.0, Color32::WHITE, 0.9 * fade);
    fx.sparkle(head, 12.0, ice, 0.8 * fade, fx.t * 0.2);
}

fn nebula_clouds(fx: &Fx) {
    fx.backdrop_stars(90.0);
    let colors = [rgb(150, 80, 220), rgb(60, 110, 230), rgb(230, 80, 150), rgb(70, 190, 210)];
    for i in 0..12u32 {
        let p = fx.wander(i, 0.03);
        let breathe = 1.0 + 0.12 * (fx.t * 0.2 + unit(i, 2) * TAU).sin();
        let c = pick(&colors, i);
        let rx = fx.w() * (0.14 + 0.1 * unit(i, 3)) * breathe;
        let ry = fx.h() * (0.12 + 0.08 * unit(i, 4)) * breathe;
        fx.blob(p, rx, ry, fx.col(c, 0.09));
        fx.radial(
            p,
            rx * 0.6,
            ry * 0.6,
            &[(0.0, fx.add(mix(c, Color32::WHITE, 0.25), 0.1)), (1.0, CLEAR)],
        );
    }
    for i in 0..8u32 {
        let p = fx.wander(i + 50, 0.03);
        let tw = 0.5 + 0.5 * fx.twinkle(i + 50, 0.8);
        fx.sparkle(p, 6.0 + 6.0 * unit(i, 6), rgb(200, 220, 255), tw, 0.0);
    }
}

fn glowing_threads(fx: &Fx) {
    let n = fx.count(34.0).clamp(24, 60);
    let nodes: Vec<(Pos2, Color32)> = (0..n)
        .map(|i| {
            let hue = 0.52 + 0.25 * unit(i, 1) + fx.t * 0.01;
            (fx.wander(i, 0.07), hsv(hue, 0.55, 1.0))
        })
        .collect();
    let limit = fx.min_side() * 0.28;
    for i in 0..nodes.len() {
        for j in (i + 1)..nodes.len() {
            let d = nodes[i].0.distance(nodes[j].0);
            if d < limit {
                let a = (1.0 - d / limit).powf(1.5) * 0.5;
                fx.glow_line(&[nodes[i].0, nodes[j].0], 1.2, mix(nodes[i].1, nodes[j].1, 0.5), a);
            }
        }
    }
    for (i, &(p, c)) in nodes.iter().enumerate() {
        let tw = 0.6 + 0.4 * fx.twinkle(i as u32, 0.9);
        fx.glow(p, 16.0, c, 0.45 * tw);
        fx.p.circle_filled(p, 2.0, fx.add(Color32::WHITE, 0.8 * tw));
    }
}

fn breathing_vignette(fx: &Fx) {
    let breath = 0.5 + 0.5 * (fx.t * TAU / 7.0).sin();
    let c = fx.r.center();
    let edge = |inner: f32, color: Color32| {
        fx.radial(
            c,
            fx.w() * 0.75,
            fx.h() * 0.75,
            &[(0.0, CLEAR), (inner, CLEAR), (0.94, color), (1.0, color)],
        );
    };
    edge(0.45, fx.col(Color32::BLACK, 0.3 + 0.25 * breath));
    let tint = hsv(0.62 + 0.12 * (fx.t * 0.03).sin(), 0.65, 1.0);
    edge(0.5, fx.add(tint, 0.18 + 0.22 * breath));
    fx.glow(c, fx.min_side() * 0.6, rgb(255, 230, 200), 0.02 + 0.05 * (1.0 - breath));
}

fn falling_ash(fx: &Fx) {
    let low = Rect::from_min_max(fx.at(0.0, 0.6), fx.r.right_bottom());
    fx.vgrad(low, CLEAR, fx.add(rgb(255, 110, 40), 0.14));
    for i in 0..fx.count(90.0) {
        let depth = 0.5 + 0.5 * unit(i, 1);
        let p = fx.drift(i, Vec2::new(6.0, 18.0) * depth, 16.0, 16.0);
        if unit(i, 9) > 0.8 {
            let c = mix(rgb(255, 120, 40), rgb(255, 200, 90), unit(i, 4));
            let tw = 0.5 + 0.5 * fx.twinkle(i, 2.2);
            fx.glow(p, 6.0 * depth, c, 0.4 * tw);
            fx.p.circle_filled(p, 1.0, fx.add(c, 0.9 * tw));
            continue;
        }
        let dark = unit(i, 2) > 0.7;
        let c = if dark { rgb(85, 85, 92) } else { rgb(175, 175, 182) };
        let size = (1.2 + 2.2 * unit(i, 3)) * depth;
        let spin = fx.t * (0.5 + unit(i, 5)) * if unit(i, 6) > 0.5 { 1.0 } else { -1.0 };
        let flake: Vec<Pos2> = (0..5u32)
            .map(|j| {
                let a = j as f32 / 5.0 * TAU + spin;
                let r = size * (0.6 + 0.4 * unit(i * 5 + j, 7));
                p + rot(Vec2::new(a.cos() * r, a.sin() * r * 0.6), spin * 0.5)
            })
            .collect();
        let a = 0.4 + 0.25 * depth;
        fx.fan(p, &flake, fx.col(c, a), fx.col(c, a * 0.7));
    }
}

fn slow_rising_embers(fx: &Fx) {
    let low = Rect::from_min_max(fx.at(0.0, 0.65), fx.r.right_bottom());
    fx.vgrad(low, CLEAR, fx.add(rgb(255, 90, 30), 0.18));
    for i in 0..fx.count(45.0) {
        let depth = 0.4 + 0.6 * unit(i, 1);
        let p = fx.drift(i, Vec2::new(3.0, -16.0) * depth, 18.0, 20.0);
        let rise = ((fx.r.bottom() - p.y) / fx.h()).clamp(0.0, 1.0);
        let fade = (1.0 - rise).powf(0.7);
        let flick = 0.6 + 0.4 * fx.twinkle(i, 2.0);
        let c = mix(rgb(255, 80, 30), rgb(255, 200, 80), unit(i, 2));
        let a = fade * flick;
        fx.streak(p, p + Vec2::new(-1.5, 10.0) * depth, 0.6 + 1.6 * depth, fx.add(c, 0.35 * a));
        fx.glow(p, 6.0 + 12.0 * depth, c, 0.55 * a);
        fx.p.circle_filled(p, 1.0 + 0.8 * depth, fx.add(mix(c, Color32::WHITE, 0.5), 0.9 * a));
    }
}

fn rain_on_glass(fx: &Fx) {
    let lights = [
        rgb(255, 170, 80),
        rgb(255, 90, 120),
        rgb(90, 180, 255),
        rgb(255, 220, 140),
        rgb(140, 255, 200),
    ];
    for i in 0..14u32 {
        let p = fx.at(unit(i + 300, 1), 0.45 + 0.5 * unit(i + 300, 2));
        let r = 18.0 + 30.0 * unit(i + 300, 3);
        let pulse = 0.7 + 0.3 * fx.twinkle(i + 300, 0.2);
        fx.glow(p, r * 1.3, pick(&lights, i + 300), 0.3 * pulse);
    }
    fx.vgrad(fx.r, fx.col(rgb(40, 60, 90), 0.12), CLEAR);
    for i in 0..fx.count(120.0) {
        let p = fx.at(unit(i + 700, 1), unit(i + 700, 2));
        fx.p.circle_filled(p, 0.7 + 0.8 * unit(i + 700, 3), fx.add(rgb(210, 225, 245), 0.14));
    }
    for i in 0..fx.count(40.0) {
        let (k, phase) = fx.cycle(i, 5.0 + 4.0 * unit(i, 1));
        let s = seed(i, k);
        let sliding = unit(s, 8) > 0.72 && phase < 0.35;
        let slide = if sliding { phase / 0.35 } else { 0.0 };
        let p = fx.at(unit(i, 2), (unit(i, 3) + slide * 0.12).min(0.98));
        let r = 3.0 + 6.0 * unit(i, 4).powi(2);
        if sliding {
            let tail = Pos2::new(p.x, p.y - slide * fx.h() * 0.12);
            fx.streak(p, tail, r * 0.8, fx.add(rgb(200, 220, 245), 0.18));
        }
        fx.p.circle_filled(p + Vec2::new(0.0, r * 0.15), r, fx.col(rgb(10, 20, 35), 0.22));
        fx.radial(
            p,
            r,
            r * 1.05,
            &[
                (0.0, fx.add(rgb(150, 190, 230), 0.1)),
                (0.8, fx.add(rgb(180, 210, 240), 0.18)),
                (1.0, fx.add(rgb(220, 235, 255), 0.3)),
            ],
        );
        fx.soft_ring(p, r * 0.7, r * 0.3, 1.0, 0.4, 2.3, |f| {
            fx.add(Color32::WHITE, 0.3 * (f * PI).sin())
        });
        fx.p.circle_filled(p + Vec2::new(-r * 0.3, -r * 0.35), r * 0.25, fx.add(Color32::WHITE, 0.7));
    }
}

fn floating_light_orbs(fx: &Fx) {
    for i in 0..7u32 {
        let phase = unit(i, 1) * TAU;
        let speed = 0.15 + 0.1 * unit(i, 2);
        let at = |t: f32| {
            fx.at(
                0.5 + 0.32 * (t * speed + phase).sin(),
                0.5 + 0.28 * (t * speed * 2.0 + phase).sin(),
            )
        };
        let c = hsv((unit(i, 3) + fx.t * 0.02).fract(), 0.45, 1.0);
        let r = 20.0 + 20.0 * unit(i, 4);
        for ghost in 1..7u32 {
            let g = ghost as f32;
            fx.glow(at(fx.t - g * 0.35), r * 0.5, c, 0.3 * (1.0 - g / 7.0).powi(2));
        }
        let p = at(fx.t);
        fx.glow(p, r * 2.4, c, 0.22);
        fx.glow(p, r * 0.9, c, 0.35);
        fx.soft_ring(p, r * 0.9, r * 0.15, 1.0, 0.0, TAU, |_| {
            fx.add(mix(c, Color32::WHITE, 0.4), 0.18)
        });
        fx.glow(p, r * 0.35, mix(c, Color32::WHITE, 0.6), 0.8);
    }
}

fn tide_glow(fx: &Fx) {
    let swell = 0.5 + 0.5 * (fx.t * TAU / 10.0).sin();
    let amplitude = fx.h() * 0.03;
    let crest = |base: f32, phase: f32| -> Vec<Pos2> {
        (0..=64)
            .map(|s| {
                let f = s as f32 / 64.0;
                Pos2::new(fx.r.left() + f * fx.w(), wave_top(fx, f, base, amplitude, phase))
            })
            .collect()
    };
    let back = 0.72 - 0.05 * swell;
    wave_band(fx, back, amplitude, 2.1, rgb(60, 110, 220), 0.08);
    fx.glow_line(&crest(back, 2.1), 1.2, rgb(110, 160, 255), 0.2);
    let front = 0.8 - 0.07 * swell;
    wave_band(fx, front, amplitude, 0.0, rgb(40, 170, 200), 0.18 + 0.08 * swell);
    fx.glow_line(&crest(front, 0.0), 1.6, rgb(120, 255, 230), 0.55 * (0.6 + 0.4 * swell));
    for i in 0..fx.count(50.0) {
        let f = unit(i, 1);
        let y = wave_top(fx, f, front, amplitude, 0.0) + unit(i, 2) * fx.h() * 0.15;
        let p = Pos2::new(fx.r.left() + f * fx.w(), y);
        let tw = fx.twinkle(i, 1.2).powi(3);
        fx.glow(p, 4.0, rgb(120, 255, 230), 0.4 * tw);
    }
}

fn prism_drift(fx: &Fx) {
    let spectrum = [
        None,
        Some(rgb(255, 70, 70)),
        Some(rgb(255, 200, 60)),
        Some(rgb(80, 230, 110)),
        Some(rgb(70, 150, 255)),
        Some(rgb(170, 90, 255)),
        None,
    ];
    let segments = spectrum.len() - 1;
    for band in 0..3u32 {
        let travel = (fx.t * (0.025 + 0.01 * band as f32) + unit(band, 1)).rem_euclid(1.5) - 0.25;
        let width = 0.12 + 0.06 * unit(band, 2);
        let slant = 0.25;
        let a = 0.18 + 0.06 * unit(band, 3);
        let color = |j: usize, vertical: f32| {
            spectrum[j].map_or(CLEAR, |c| fx.add(c, a * vertical))
        };
        for s in 0..segments {
            let left = travel - width * 0.5 + width * s as f32 / segments as f32;
            let right = left + width / segments as f32;
            fx.quad(
                [
                    fx.at(left + slant, 0.0),
                    fx.at(right + slant, 0.0),
                    fx.at(right, 1.0),
                    fx.at(left, 1.0),
                ],
                [color(s, 1.0), color(s + 1, 1.0), color(s + 1, 0.3), color(s, 0.3)],
            );
        }
        for j in 0..5u32 {
            let v = unit(band * 10 + j, 4);
            let tw = fx.twinkle(band * 10 + j, 0.7).powi(3);
            let p = fx.at(travel + slant * (1.0 - v), v);
            fx.sparkle(p, 6.0, rgb(255, 255, 255), tw * 0.8, PI / 4.0);
        }
    }
}

fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn pick(palette: &[Color32], i: u32) -> Color32 {
    palette[(unit(i, 99) * palette.len() as f32) as usize % palette.len()]
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t) as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

fn scale(c: Color32, f: f32) -> Color32 {
    let s = |x: u8| (f32::from(x) * f.clamp(0.0, 1.0)) as u8;
    Color32::from_rgba_premultiplied(s(c.r()), s(c.g()), s(c.b()), s(c.a()))
}

fn scale_rgb(c: Color32, f: f32) -> Color32 {
    let s = |x: u8| (f32::from(x) * f.clamp(0.0, 1.0)) as u8;
    Color32::from_rgb(s(c.r()), s(c.g()), s(c.b()))
}

fn hsv(h: f32, s: f32, v: f32) -> Color32 {
    let h = h.rem_euclid(1.0) * 6.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let to = |x: f32| ((x + m) * 255.0) as u8;
    Color32::from_rgb(to(r), to(g), to(b))
}

fn rot(v: Vec2, a: f32) -> Vec2 {
    let (s, c) = a.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

fn ellipse(c: Pos2, rx: f32, ry: f32, angle: f32, n: u32) -> Vec<Pos2> {
    (0..n)
        .map(|j| {
            let th = j as f32 / n as f32 * TAU;
            c + rot(Vec2::new(th.cos() * rx, th.sin() * ry), angle)
        })
        .collect()
}

fn star_pts(c: Pos2, outer: f32, inner: f32, points: u32, angle: f32) -> Vec<Pos2> {
    (0..points * 2)
        .map(|j| {
            let r = if j % 2 == 0 { outer } else { inner };
            let a = angle - PI / 2.0 + j as f32 / (points * 2) as f32 * TAU;
            c + Vec2::new(a.cos(), a.sin()) * r
        })
        .collect()
}

fn seed(i: u32, k: u32) -> u32 {
    i.wrapping_mul(7919).wrapping_add(k.wrapping_mul(104_729))
}

fn unit(index: u32, channel: u32) -> f32 {
    let mut value = index
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add(channel.wrapping_mul(0x85EB_CA6B));
    value ^= value >> 16;
    value = value.wrapping_mul(0x7FEB_352D);
    value ^= value >> 15;
    (value & 0x00FF_FFFF) as f32 / 16_777_215.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_is_listed_once() {
        let mut seen = Vec::new();
        for group in AmbientEffect::GROUPS {
            assert!(!group.title.is_empty());
            for effect in group.effects {
                assert!(!seen.contains(effect), "{}", effect.label());
                seen.push(*effect);
                assert_ne!(effect.label(), "None");
            }
        }
        assert_eq!(seen.len(), 70);
        assert_eq!(AmbientEffect::None.label(), "None");
    }

    #[test]
    fn every_effect_paints_without_panicking() {
        let ctx = eframe::egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            let painter = ctx.layer_painter(eframe::egui::LayerId::background());
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 450.0));
            for group in AmbientEffect::GROUPS {
                for &effect in group.effects {
                    for time in [0.0, 1.3, 7.9, 1234.5] {
                        paint(&painter, rect, effect, time, 80);
                    }
                }
            }
        });
    }
}
