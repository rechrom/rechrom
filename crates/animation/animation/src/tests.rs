use super::*;
use compositor_animation::keyframed_animation_curve::TransformOperation;
use cssom::CSSDeclaration;
use foundation::LayoutSize;
use std::time::Instant;

#[test]
fn accumulates_targeted_properties_until_commit() {
    let mut engine = AnimationEngine::default();
    for (node_id, property) in [(7, "opacity"), (9, "transform")] {
        let output = engine
            .ApplyMutation(AnimationMutation::Tick(AnimationTick {
                monotonic_time: 1.0,
                samples: vec![AnimationStyleSample {
                    node_id,
                    effect_id: node_id,
                    declarations: vec![CSSDeclaration {
                        property: property.into(),
                        value: "1".into(),
                        important: false,
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }))
            .unwrap();
        let PaintMutation::SetTargetedProperties { node_ids } = &output.paint[0] else {
            panic!("expected targeted paint mutation")
        };
        assert!(node_ids.contains(&node_id));
    }
    engine
        .ApplyMutation(AnimationMutation::CommitPaint)
        .unwrap();
    let output = engine
        .ApplyMutation(AnimationMutation::Tick(AnimationTick {
            monotonic_time: 2.0,
            samples: vec![AnimationStyleSample {
                node_id: 11,
                effect_id: 11,
                declarations: vec![CSSDeclaration {
                    property: "width".into(),
                    value: "1px".into(),
                    important: false,
                }],
                ..Default::default()
            }],
            ..Default::default()
        }))
        .unwrap();
    assert_eq!(
        output.paint,
        vec![PaintMutation::SetTargetedProperties {
            node_ids: Vec::new()
        }]
    );
}

#[test]
fn begin_frame_order_is_scoped_to_the_source() {
    let mut engine = AnimationEngine::default();
    let start = Instant::now();
    engine
        .ApplyMutation(AnimationMutation::BeginFrame {
            source_id: 3,
            begin_frame_sequence: 90,
            frame_time: start,
        })
        .unwrap();
    engine
        .ApplyMutation(AnimationMutation::BeginFrame {
            source_id: 4,
            begin_frame_sequence: 1,
            frame_time: start,
        })
        .unwrap();
    assert!(matches!(
        engine.ApplyMutation(AnimationMutation::BeginFrame {
            source_id: 4,
            begin_frame_sequence: 0,
            frame_time: start,
        }),
        Err(AnimationError::OutOfOrderFrame)
    ));
}

#[test]
fn compositor_resolves_percentage_pivot_and_rebinds_on_resize() {
    use compositor_animation::compositor_mutation::PropertyAnimationMutation;
    use compositor_animation::gfx_keyframe_model::LimitDirection;
    use compositor_animation::keyframe_model::CompositorAnimationCurve;
    use compositor_animations::{CompositorAnimationBinding, CompositorTargetProperty};
    use scroll_animation::{TimeDelta, TimeTicks};

    let mut engine = AnimationEngine::default();
    let keyframe = |offset, angle| CSSKeyframe {
        offset,
        declarations: vec![CSSDeclaration {
            property: "transform".into(),
            value: format!("translate(50%,25%) rotate({angle}deg) translate(-50%,-25%)"),
            important: false,
        }],
    };
    let definition = CSSAnimationDefinition {
        key: CSSAnimationKey {
            node_id: 7,
            list_index: 0,
        },
        name: "spin".into(),
        timing: CSSAnimationTiming {
            delay: 0.0,
            duration: 1.0,
            iterations: f64::INFINITY,
            direction: CSSPlaybackDirection::Normal,
            fill: CSSFillMode::None,
            play_state: CSSPlayState::Running,
            easing: CSSTimingFunction::Linear,
        },
        keyframes: vec![keyframe(0.0, 0), keyframe(1.0, 360)],
    };
    engine
        .ApplyMutation(AnimationMutation::ApplyCSSAnimationUpdate(
            CSSAnimationUpdate {
                elements: vec![ElementCSSAnimationUpdate {
                    node_id: 7,
                    animations: vec![definition],
                }],
                transitions: Vec::new(),
            },
        ))
        .unwrap();
    let mut binding = CompositorAnimationBinding {
        node_id: 7,
        property: CompositorTargetProperty::Transform,
        element_id: 17,
        reference_box: None,
    };
    let clock = |_| TimeTicks::default();
    assert!(engine
        .PlanCompositorAnimationStarts(&[binding], &clock)
        .is_empty());
    for (width, height) in [(80.0, 40.0), (120.0, 40.0), (120.0, 60.0)] {
        binding.reference_box = Some(LayoutSize { width, height });
        let mut starts = engine.PlanCompositorAnimationStarts(&[binding], &clock);
        assert_eq!(starts.len(), 1);
        let start = starts.pop().unwrap();
        let PropertyAnimationMutation::Install {
            curve: CompositorAnimationCurve::Transform(curve),
            ..
        } = start.mutation
        else {
            panic!("expected a cc transform curve")
        };
        let x = width / 2.0;
        let y = height / 4.0;
        assert_eq!(
            curve.GetValue(TimeDelta::Microseconds(250_000), LimitDirection::RIGHT),
            vec![
                TransformOperation::Translate { x, y, z: 0.0 },
                TransformOperation::RotateZ { degrees: 90.0 },
                TransformOperation::Translate {
                    x: -x,
                    y: -y,
                    z: 0.0
                },
            ]
        );
        engine.DidStartAnimationOnCompositor(start.key, start.property, start.installation);
        assert!(engine
            .PlanCompositorAnimationStarts(&[binding], &clock)
            .is_empty());
    }
}

#[test]
fn transition_playback_and_window_observe_the_same_document() {
    use script_animation::{AnimationEventKind, ScriptAnimationNotification};
    use std::time::Duration;
    let mut engine = AnimationEngine::WithoutScript();
    assert!(!engine.HasScriptAnimations());
    engine.EnableScriptAnimations();
    assert_eq!(engine.HasScriptAnimations(), WEB_ANIMATIONS_ENABLED);
    let start = Instant::now();
    let frame = |ms: u64| AnimationMutation::BeginFrame {
        source_id: 1,
        begin_frame_sequence: ms,
        frame_time: start + Duration::from_millis(ms),
    };
    engine.ApplyMutation(frame(0)).unwrap();
    engine
        .ApplyMutation(AnimationMutation::ApplyCSSAnimationUpdate(
            CSSAnimationUpdate {
                elements: Vec::new(),
                transitions: vec![ElementCSSTransitionUpdate {
                    node_id: 7,
                    listed_properties: None,
                    properties: vec![CSSTransitionPropertyUpdate {
                        property: "opacity".into(),
                        before: "0".into(),
                        after: "1".into(),
                        timing: Some(CSSTransitionTiming {
                            delay: 0.,
                            duration: 1.,
                            easing: CSSTimingFunction::Linear,
                        }),
                        allow_discrete: false,
                    }],
                }],
            },
        ))
        .unwrap();
    let first = engine.ImageSample();
    engine.ApplyMutation(frame(500)).unwrap();
    assert!(!engine.MatchesImageSample(&first));
    let mut id = None;
    engine.RunCSSAnimationObjects(&mut |objects| {
        let transition = objects.Objects().pop().unwrap().id;
        id = Some(transition);
        assert_eq!(objects.CurrentTime(transition), Some(500.));
        objects.Pause(transition).unwrap();
    });
    let id = id.unwrap();
    let paused = engine.ImageSample();
    let mut next = engine.for_document();
    assert!(!next.HasScriptAnimations());
    assert_eq!(next.ImageSample().transitions.len(), 0);
    next.EnableScriptAnimations();
    assert_eq!(next.HasScriptAnimations(), WEB_ANIMATIONS_ENABLED);
    engine.ApplyMutation(frame(1250)).unwrap();
    assert!(engine.MatchesImageSample(&paused));
    let output = engine.RunCSSAnimationObjects(&mut |objects| {
        assert_eq!(objects.CurrentTime(id), Some(500.));
        objects.Cancel(id).unwrap();
        assert!(objects.Info(id).is_none());
    });
    assert!(output
        .events
        .iter()
        .any(|event| event.event_type == "transitioncancel"));
    assert!(!engine.MatchesImageSample(&paused));
    let mut notified = false;
    engine.RunScriptAnimations(1250., &mut |objects| {
        notified = objects.TakeNotifications().iter().any(|event| {
            matches!(event, ScriptAnimationNotification::QueueEvent {
                animation, kind: AnimationEventKind::Cancel, ..
            } if *animation == id)
        });
    });
    assert_eq!(notified, WEB_ANIMATIONS_ENABLED);
    if WEB_ANIMATIONS_ENABLED {
        assert!(!next.ScriptAnimations().HasNotifications());
    }
}
