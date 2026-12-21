//! StereoPannerHandler (platform/audio/stereo_panner.cc) and PannerHandler
//! (panner_handler.cc with platform/audio/equal_power_panner.cc,
//! distance_effect.cc and cone_effect.cc) over the AudioListener's params.
//!
//! PannerNode's "HRTF" model renders with the equal-power panner: Blink's
//! HRTFPanner needs the IRCAM HRTF database (hrtf_database.cc resources),
//! which is not bundled. The panning model attribute still reads back
//! "HRTF".

use super::{NodeProperty, RenderArgs};
use crate::audio_bus::{AudioBus, RENDER_QUANTUM_FRAMES};

const HALF_PI: f64 = std::f64::consts::FRAC_PI_2;

/// StereoPannerHandler::Process (stereo_panner.cc PanWithSampleAccurateValues
/// / PanToTargetValue): equal-power panning of a mono or stereo input.
pub(crate) fn ProcessStereoPanner(args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
    let input = &args.inputs[0];
    let output = &mut outputs[0];
    output.SetNumberOfChannels(2);
    let pan = &args.params[0];
    let mono = input.NumberOfChannels() == 1;
    for i in 0..RENDER_QUANTUM_FRAMES {
        let value = (if pan.sample_accurate { pan.values[i] } else { pan.Final() }).clamp(-1.0, 1.0) as f64;
        let (left, right) = if mono {
            let x = (value + 1.0) * 0.5;
            let sample = input.Channel(0)[i] as f64;
            (sample * (x * HALF_PI).cos(), sample * (x * HALF_PI).sin())
        } else {
            let (in_left, in_right) = (input.Channel(0)[i] as f64, input.Channel(1)[i] as f64);
            if value <= 0.0 {
                let x = value + 1.0;
                (in_left + in_right * (x * HALF_PI).cos(), in_right * (x * HALF_PI).sin())
            } else {
                let x = value;
                (in_left * (x * HALF_PI).cos(), in_right + in_left * (x * HALF_PI).sin())
            }
        };
        output.ChannelMut(0)[i] = left as f32;
        output.ChannelMut(1)[i] = right as f32;
    }
}

/// PannerNode.panningModel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanningModel {
    EqualPower,
    HRTF,
}

impl PanningModel {
    pub fn Parse(text: &str) -> Option<Self> {
        match text {
            "equalpower" => Some(Self::EqualPower),
            "HRTF" => Some(Self::HRTF),
            _ => None,
        }
    }
    pub fn Name(self) -> &'static str {
        match self {
            Self::EqualPower => "equalpower",
            Self::HRTF => "HRTF",
        }
    }
}

/// PannerNode.distanceModel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistanceModel {
    Linear,
    Inverse,
    Exponential,
}

impl DistanceModel {
    pub fn Parse(text: &str) -> Option<Self> {
        Some(match text {
            "linear" => Self::Linear,
            "inverse" => Self::Inverse,
            "exponential" => Self::Exponential,
            _ => return None,
        })
    }
    pub fn Name(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Inverse => "inverse",
            Self::Exponential => "exponential",
        }
    }
}

type Vector = [f64; 3];

fn Sub(a: Vector, b: Vector) -> Vector {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn Dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn Cross(a: Vector, b: Vector) -> Vector {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn Length(a: Vector) -> f64 {
    Dot(a, a).sqrt()
}
fn Normalize(a: Vector) -> Vector {
    let length = Length(a);
    if length == 0.0 {
        a
    } else {
        [a[0] / length, a[1] / length, a[2] / length]
    }
}

/// PannerHandler.
pub(crate) struct PannerKernel {
    pub panning_model: PanningModel,
    pub distance_model: DistanceModel,
    pub ref_distance: f64,
    pub max_distance: f64,
    pub rolloff_factor: f64,
    pub cone_inner_angle: f64,
    pub cone_outer_angle: f64,
    pub cone_outer_gain: f64,
}

impl Default for PannerKernel {
    fn default() -> Self {
        Self {
            panning_model: PanningModel::EqualPower,
            distance_model: DistanceModel::Inverse,
            ref_distance: 1.0,
            max_distance: 10000.0,
            rolloff_factor: 1.0,
            cone_inner_angle: 360.0,
            cone_outer_angle: 360.0,
            cone_outer_gain: 0.0,
        }
    }
}

impl PannerKernel {
    pub fn SetProperty(&mut self, property: NodeProperty) {
        match property {
            NodeProperty::PanningModel(model) => self.panning_model = model,
            NodeProperty::DistanceModel(model) => self.distance_model = model,
            NodeProperty::RefDistance(value) => self.ref_distance = value,
            NodeProperty::MaxDistance(value) => self.max_distance = value,
            NodeProperty::RolloffFactor(value) => self.rolloff_factor = value,
            NodeProperty::ConeInnerAngle(value) => self.cone_inner_angle = value,
            NodeProperty::ConeOuterAngle(value) => self.cone_outer_angle = value,
            NodeProperty::ConeOuterGain(value) => self.cone_outer_gain = value,
            _ => {}
        }
    }

    // PannerHandler::CalculateAzimuthElevation.
    fn AzimuthElevation(source: Vector, listener: Vector, forward: Vector, up: Vector) -> (f64, f64) {
        let source_listener = Sub(source, listener);
        if Length(source_listener) == 0.0 {
            return (0.0, 0.0);
        }
        let source_listener = Normalize(source_listener);
        let listener_right = Normalize(Cross(forward, up));
        let forward_norm = Normalize(forward);
        let up = Cross(listener_right, forward_norm);
        let up_projection = Dot(source_listener, up);
        let projected = Normalize(Sub(
            source_listener,
            [up[0] * up_projection, up[1] * up_projection, up[2] * up_projection],
        ));
        let mut azimuth = Dot(projected, listener_right).clamp(-1.0, 1.0).acos().to_degrees();
        if Dot(projected, forward_norm) < 0.0 {
            azimuth = 360.0 - azimuth;
        }
        azimuth = if (0.0..=270.0).contains(&azimuth) { 90.0 - azimuth } else { 450.0 - azimuth };
        let mut elevation = 90.0 - Dot(source_listener, up).clamp(-1.0, 1.0).acos().to_degrees();
        if elevation > 90.0 {
            elevation = 180.0 - elevation;
        } else if elevation < -90.0 {
            elevation = -180.0 - elevation;
        }
        (azimuth, elevation)
    }

    // DistanceEffect::Gain.
    fn DistanceGain(&self, distance: f64) -> f64 {
        let (reference, max, rolloff) = (self.ref_distance, self.max_distance, self.rolloff_factor);
        match self.distance_model {
            DistanceModel::Linear => {
                let distance = distance.min(max).max(reference);
                let span = max - reference;
                if span <= 0.0 {
                    return 1.0;
                }
                1.0 - rolloff.min(1.0) * (distance - reference) / span
            }
            DistanceModel::Inverse => {
                let distance = distance.max(reference);
                if reference + rolloff * (distance - reference) == 0.0 {
                    return 1.0;
                }
                reference / (reference + rolloff * (distance - reference))
            }
            DistanceModel::Exponential => {
                let distance = distance.max(reference);
                if reference == 0.0 {
                    return 1.0;
                }
                (distance / reference).powf(-rolloff)
            }
        }
    }

    // ConeEffect::Gain.
    fn ConeGain(&self, source: Vector, orientation: Vector, listener: Vector) -> f64 {
        if Length(orientation) == 0.0 || (self.cone_inner_angle == 360.0 && self.cone_outer_angle == 360.0) {
            return 1.0;
        }
        let source_to_listener = Normalize(Sub(listener, source));
        let orientation = Normalize(orientation);
        let angle = Dot(source_to_listener, orientation).clamp(-1.0, 1.0).acos().to_degrees().abs();
        let abs_inner = self.cone_inner_angle.abs() / 2.0;
        let abs_outer = self.cone_outer_angle.abs() / 2.0;
        if angle <= abs_inner {
            1.0
        } else if angle >= abs_outer {
            self.cone_outer_gain
        } else {
            let x = (angle - abs_inner) / (abs_outer - abs_inner);
            (1.0 - x) + self.cone_outer_gain * x
        }
    }

    /// PannerHandler::Process with the equal-power panner, the panner and
    /// listener state sampled once per quantum.
    pub fn Process(&mut self, args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
        let input = &args.inputs[0];
        let output = &mut outputs[0];
        output.SetNumberOfChannels(2);
        let p = args.params;
        let source = [p[0].Final() as f64, p[1].Final() as f64, p[2].Final() as f64];
        let orientation = [p[3].Final() as f64, p[4].Final() as f64, p[5].Final() as f64];
        let (listener, forward, up) = match args.listener {
            Some(l) if l.len() >= 9 => (
                [l[0].Final() as f64, l[1].Final() as f64, l[2].Final() as f64],
                [l[3].Final() as f64, l[4].Final() as f64, l[5].Final() as f64],
                [l[6].Final() as f64, l[7].Final() as f64, l[8].Final() as f64],
            ),
            _ => ([0.0; 3], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        };
        let (mut azimuth, _elevation) = Self::AzimuthElevation(source, listener, forward, up);
        let distance = Length(Sub(source, listener));
        let gain = self.DistanceGain(distance) * self.ConeGain(source, orientation, listener);
        // EqualPowerPanner::CalculateDesiredGain.
        azimuth = azimuth.clamp(-180.0, 180.0);
        if azimuth < -90.0 {
            azimuth = -180.0 - azimuth;
        } else if azimuth > 90.0 {
            azimuth = 180.0 - azimuth;
        }
        let mono = input.NumberOfChannels() == 1;
        let position = if mono {
            (azimuth + 90.0) / 180.0
        } else if azimuth <= 0.0 {
            (azimuth + 90.0) / 90.0
        } else {
            azimuth / 90.0
        };
        let gain_left = (HALF_PI * position).cos();
        let gain_right = (HALF_PI * position).sin();
        for i in 0..RENDER_QUANTUM_FRAMES {
            let (left, right) = if mono {
                let sample = input.Channel(0)[i] as f64;
                (sample * gain_left, sample * gain_right)
            } else {
                let (in_left, in_right) = (input.Channel(0)[i] as f64, input.Channel(1)[i] as f64);
                if azimuth <= 0.0 {
                    (in_left + in_right * gain_left, in_right * gain_right)
                } else {
                    (in_left * gain_left, in_right + in_left * gain_right)
                }
            };
            output.ChannelMut(0)[i] = (left * gain) as f32;
            output.ChannelMut(1)[i] = (right * gain) as f32;
        }
    }
}
