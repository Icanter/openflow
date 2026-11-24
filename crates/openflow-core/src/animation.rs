use crate::types::*;

pub fn evaluate_keyframe<T: Clone + std::ops::Add<Output = T> + std::ops::Sub<Output = T> + std::ops::Mul<f64, Output = T>>(
    keyframes: &[Keyframe<T>],
    time: f64,
) -> Option<T> {
    if keyframes.is_empty() { return None; }
    if keyframes.len() == 1 { return Some(keyframes[0].value.clone()); }

    let mut prev = &keyframes[0];
    let mut next = &keyframes[keyframes.len() - 1];

    for i in 0..keyframes.len() - 1 {
        if time >= keyframes[i].time && time <= keyframes[i + 1].time {
            prev = &keyframes[i];
            next = &keyframes[i + 1];
            break;
        }
    }

    if time <= prev.time { return Some(prev.value.clone()); }
    if time >= next.time { return Some(next.value.clone()); }

    let duration = next.time - prev.time;
    let t = if duration == 0.0 { 0.0 } else { (time - prev.time) / duration };
    let eased = apply_easing(t, &prev.easing);

    Some(prev.value.clone() + (next.value.clone() - prev.value.clone()) * eased)
}

fn apply_easing(t: f64, easing: &EasingType) -> f64 {
    match easing {
        EasingType::Linear => t,
        EasingType::EaseInQuad => t * t,
        EasingType::EaseOutQuad => t * (2.0 - t),
        EasingType::EaseInOutQuad => if t < 0.5 { 2.0 * t * t } else { -1.0 + (4.0 - 2.0 * t) * t },
        EasingType::EaseInCubic => t * t * t,
        EasingType::EaseOutCubic => { let t = t - 1.0; t * t * t + 1.0 },
        EasingType::EaseInOutCubic => if t < 0.5 { 4.0 * t * t * t } else { let t = 2.0 * t - 2.0; 0.5 * t * t * t + 1.0 },
        _ => t, // fallback for complex easings
    }
}