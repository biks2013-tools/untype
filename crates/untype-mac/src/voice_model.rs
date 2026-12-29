//! The model that tells voices apart (plan-002; not in the Swift app):
//! ERes2Net of 3D-Speaker (Apache 2.0), converted to Core ML
//! (`packaging/voice`), and the strangers' voices it is compared with.

use std::f32::consts::PI;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2::AnyThread as _;
use objc2_core_ml::{
    MLDictionaryFeatureProvider, MLFeatureProvider, MLFeatureValue, MLModel, MLModelConfiguration, MLMultiArray,
    MLMultiArrayDataType,
};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSNumber, NSString, NSURL};
use untype_core::voice_judge::VoiceModel;

/// Written into the profile: prints of another model cannot be compared.
pub const MODEL_NAME: &str = "eres2net-base-200k/1";
const SAMPLES: usize = 24_000;
const FRAMES: usize = 148;
const BANDS: usize = 80;
const PRINT: usize = 512;

/// The voices of about 400 people reading in seven languages (FLEURS, CC BY
/// 4.0), as prints of this model, a byte a value.
pub fn strangers() -> &'static [Vec<f32>] {
    static STRANGERS: LazyLock<Vec<Vec<f32>>> = LazyLock::new(|| {
        include_bytes!("voice_strangers.bin")
            .chunks_exact(PRINT)
            .map(|row| normalized(row.iter().map(|value| f32::from(value.cast_signed())).collect()))
            .collect()
    });
    &STRANGERS
}

fn normalized(mut vector: Vec<f32>) -> Vec<f32> {
    let length = vector.iter().map(|value| value * value).sum::<f32>().sqrt().max(f32::MIN_POSITIVE);
    vector.iter_mut().for_each(|value| *value /= length);
    vector
}

// MARK: - What the model hears

/// The power of 512 samples at each frequency (radix 2, in place).
fn power_spectrum(frame: &[f32; 512]) -> [f32; 257] {
    let mut real = [0f32; 512];
    let mut imaginary = [0f32; 512];
    for (index, value) in frame.iter().enumerate() {
        real[index.reverse_bits() >> (usize::BITS - 9)] = *value;
    }
    static TURNS: LazyLock<Vec<(f32, f32)>> = LazyLock::new(|| {
        (0..256).map(|step| -2.0 * PI * step as f32 / 512.0).map(|angle| (angle.cos(), angle.sin())).collect()
    });
    let mut half = 1;
    while half < 512 {
        for start in (0..512).step_by(half * 2) {
            for step in 0..half {
                let (cos, sin) = TURNS[step * (256 / half)];
                let (a, b) = (start + step, start + step + half);
                let turned = (real[b] * cos - imaginary[b] * sin, real[b] * sin + imaginary[b] * cos);
                (real[b], imaginary[b]) = (real[a] - turned.0, imaginary[a] - turned.1);
                (real[a], imaginary[a]) = (real[a] + turned.0, imaginary[a] + turned.1);
            }
        }
        half *= 2;
    }
    std::array::from_fn(|at| real[at] * real[at] + imaginary[at] * imaginary[at])
}

/// The weight of each frequency in each band (Kaldi's mel bands, 20 Hz to
/// 8 kHz).
static MEL: LazyLock<Vec<(usize, Vec<f32>)>> = LazyLock::new(|| {
    let mel = |frequency: f32| 1127.0 * (1.0 + frequency / 700.0).ln();
    let (low, high) = (mel(20.0), mel(8000.0));
    let step = (high - low) / (BANDS + 1) as f32;
    (0..BANDS)
        .map(|band| {
            let left = low + band as f32 * step;
            let (center, right) = (left + step, left + 2.0 * step);
            let weights = (0..256).map(|bin| {
                let at = mel(bin as f32 * 16_000.0 / 512.0);
                if at <= left || at >= right {
                    0.0
                } else if at <= center {
                    (at - left) / (center - left)
                } else {
                    (right - at) / (right - center)
                }
            });
            let weights: Vec<f32> = weights.collect();
            let first = weights.iter().position(|weight| *weight > 0.0).unwrap_or(0);
            let last = weights.iter().rposition(|weight| *weight > 0.0).unwrap_or(0);
            (first, weights[first..=last].to_vec())
        })
        .collect()
});

/// The loudness of 80 bands every 10 ms, as Kaldi computes it, without the
/// average of each band. The level of the microphone makes no difference.
#[doc(hidden)]
pub fn features(samples: &[f32]) -> Vec<f32> {
    static SHAPE: LazyLock<Vec<f32>> = LazyLock::new(|| {
        (0..400).map(|at| (0.5 - 0.5 * (2.0 * PI * at as f32 / 399.0).cos()).powf(0.85)).collect()
    });
    let level = (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len().max(1) as f32).sqrt();
    let samples: Vec<f32> = samples.iter().map(|sample| (sample / (level + 1e-9) * 0.05).clamp(-1.0, 1.0)).collect();
    let count = if samples.len() < 400 { 0 } else { 1 + (samples.len() - 400) / 160 };
    let mut features = Vec::with_capacity(count * BANDS);
    for start in (0..count).map(|index| index * 160) {
        let mut frame = [0f32; 512];
        frame[..400].copy_from_slice(&samples[start..start + 400]);
        let mean = frame[..400].iter().sum::<f32>() / 400.0;
        frame[..400].iter_mut().for_each(|sample| *sample -= mean);
        for at in (1..400).rev() {
            frame[at] -= 0.97 * frame[at - 1];
        }
        frame[0] -= 0.97 * frame[0];
        frame.iter_mut().zip(SHAPE.iter()).for_each(|(sample, shape)| *sample *= shape);
        let power = power_spectrum(&frame);
        for (first, weights) in MEL.iter() {
            let energy: f32 = weights.iter().zip(&power[*first..]).map(|(weight, power)| weight * power).sum();
            features.push(energy.max(f32::EPSILON).ln());
        }
    }
    for band in 0..BANDS {
        let mean = features.iter().skip(band).step_by(BANDS).sum::<f32>() / count.max(1) as f32;
        features.iter_mut().skip(band).step_by(BANDS).for_each(|value| *value -= mean);
    }
    features
}

// MARK: - The model

struct Loaded(Retained<MLModel>);

// SAFETY: used by one thread at a time (the mutex around it); a model is not
// bound to the thread that loaded it.
unsafe impl Send for Loaded {}

pub struct CoreMLVoiceModel {
    model: Mutex<Loaded>,
}

impl CoreMLVoiceModel {
    fn bundled_path() -> Option<PathBuf> {
        let folder = NSBundle::mainBundle().resourcePath().map(|path| PathBuf::from(path.to_string()));
        folder.map(|folder| folder.join("VoicePrint.mlmodelc")).filter(|path| path.is_dir())
    }

    /// Whether the running app has the model (one outside its package has not).
    pub fn is_bundled() -> bool {
        Self::bundled_path().is_some()
    }

    /// The model inside the running app; an error outside a packaged one.
    pub fn bundled() -> Result<Self, String> {
        Self::load(&Self::bundled_path().ok_or("the voice model is not part of this build of untype")?)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        autoreleasepool(|_| {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
            // SAFETY: plain initializers; the errors are returned.
            let model = unsafe {
                let configuration = MLModelConfiguration::new();
                MLModel::modelWithContentsOfURL_configuration_error(&url, &configuration)
            };
            let model = model.map_err(|error| format!("the voice model cannot be loaded: {}", error.localizedDescription()))?;
            Ok(Self { model: Mutex::new(Loaded(model)) })
        })
    }

    /// The only one of the process: loading takes a moment.
    pub fn shared() -> Result<Arc<Self>, String> {
        static SHARED: Mutex<Option<Arc<CoreMLVoiceModel>>> = Mutex::new(None);
        let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(model) = &*shared {
            return Ok(model.clone());
        }
        let model = Arc::new(Self::bundled()?);
        *shared = Some(model.clone());
        Ok(model)
    }
}

impl VoiceModel for CoreMLVoiceModel {
    fn print(&self, samples: &[f32]) -> Result<Vec<f32>, String> {
        if samples.len() != SAMPLES {
            return Err(format!("the voice model takes {SAMPLES} samples, not {}", samples.len()));
        }
        let features = features(samples);
        let failure = |error: Retained<objc2_foundation::NSError>| {
            format!("the voice model failed: {}", error.localizedDescription())
        };
        autoreleasepool(|_| {
            // SAFETY: the array has the shape and the type written below and
            // is filled within its bounds, by its own strides; the names are
            // the model's.
            unsafe {
                let shape = [1, FRAMES, BANDS].map(NSNumber::new_usize);
                let input = MLMultiArray::initWithShape_dataType_error(
                    MLMultiArray::alloc(),
                    &NSArray::from_retained_slice(&shape),
                    MLMultiArrayDataType::Float32,
                )
                .map_err(failure)?;
                let strides: Vec<usize> = input.strides().iter().map(|stride| stride.as_usize()).collect();
                #[allow(deprecated)]
                let data: NonNull<f32> = input.dataPointer().cast();
                for (at, value) in features.iter().enumerate() {
                    data.add(at / BANDS * strides[1] + at % BANDS * strides[2]).write(*value);
                }
                let value = MLFeatureValue::featureValueWithMultiArray(&input);
                let name = NSString::from_str("features");
                let values = NSDictionary::from_slices(&[&*name], &[&*value as &objc2::runtime::AnyObject]);
                let provider = MLDictionaryFeatureProvider::initWithDictionary_error(
                    MLDictionaryFeatureProvider::alloc(),
                    &values,
                )
                .map_err(failure)?;
                let output = {
                    let model = self.model.lock().unwrap_or_else(PoisonError::into_inner);
                    model.0.predictionFromFeatures_error(ProtocolObject::from_ref(&*provider)).map_err(failure)?
                };
                let print = output
                    .featureValueForName(&NSString::from_str("embedding"))
                    .and_then(|value| value.multiArrayValue())
                    .filter(|print| print.count() as usize == PRINT && print.dataType() == MLMultiArrayDataType::Float32)
                    .ok_or("the voice model gave no print")?;
                let stride = print.strides().iter().last().map_or(1, |stride| stride.as_usize());
                #[allow(deprecated)]
                let data: NonNull<f32> = print.dataPointer().cast();
                let print: Vec<f32> = (0..PRINT).map(|at| data.add(at * stride).read()).collect();
                if print.iter().any(|value| !value.is_finite()) {
                    return Err("the voice model gave no numbers".to_string());
                }
                Ok(normalized(print))
            }
        })
    }
}
