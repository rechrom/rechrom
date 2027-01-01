use super::*;
use compositor_animation::keyframed_animation_curve::TransformOperation;
use cssom::CSSDeclaration;
use foundation::LayoutSize;
use std::time::Instant;
use style_values::CSSPropertyID;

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
        timeline: CSSAnimationTimeline::Document,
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
        is_for_svg_child: false,
        composited: true,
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
        assert!(engine.HasCompositorAnimation(binding.node_id, binding.property));
        assert!(!engine.HasCompositorAnimation(binding.node_id, CompositorTargetProperty::Opacity));
        assert!(engine
            .PlanCompositorAnimationStarts(&[binding], &clock)
            .is_empty());
    }
    engine.CancelAllCompositorAnimations();
    assert!(!engine.HasCompositorAnimation(binding.node_id, binding.property));

    // UpdateTransformForSVGChild does not restart the model on a change
    // to the fill box. Replacing the target still resolves a new curve.
    binding.is_for_svg_child = true;
    let start = engine.PlanCompositorAnimationStarts(&[binding], &clock).pop().unwrap();
    engine.DidStartAnimationOnCompositor(start.key, start.property, start.installation);
    binding.reference_box = Some(LayoutSize { width: 180., height: 90. });
    assert!(engine
        .PlanCompositorAnimationStarts(&[binding], &clock)
        .is_empty());
    binding.element_id += 1;
    let replacement = engine.PlanCompositorAnimationStarts(&[binding], &clock).pop().unwrap();
    assert_eq!(replacement.installation.box_size, binding.reference_box.unwrap());
}

fn fade_definition() -> CSSAnimationDefinition {
    CSSAnimationDefinition {
        key: CSSAnimationKey {
            node_id: 7,
            list_index: 0,
        },
        name: "fade".into(),
        timeline: CSSAnimationTimeline::Document,
        timing: CSSAnimationTiming {
            delay: 0.0,
            duration: 1.0,
            iterations: 1.0,
            direction: CSSPlaybackDirection::Normal,
            fill: CSSFillMode::Forwards,
            play_state: CSSPlayState::Running,
            easing: CSSTimingFunction::Linear,
        },
        keyframes: [0.0, 1.0]
            .into_iter()
            .map(|offset| CSSKeyframe {
                offset,
                declarations: vec![CSSDeclaration {
                    property: "opacity".into(),
                    value: offset.to_string(),
                    important: false,
                }],
            })
            .collect(),
    }
}

fn finish_rendering(engine: &mut AnimationEngine, time: f64, pending_raf: bool) {
    engine
        .ApplyMutation(AnimationMutation::UpdateAnimationTimingForAnimationFrame {
            timeline_time: time,
        })
        .unwrap();
    engine
        .ApplyMutation(AnimationMutation::PostAnimate {
            next_frame_has_pending_raf: pending_raf,
        })
        .unwrap();
    engine
        .ApplyMutation(AnimationMutation::RenderingUpdateFinished)
        .unwrap();
}

#[test]
fn style_read_samples_the_task_time_without_advancing_frame_events() {
    use std::time::Duration;
    let mut engine = AnimationEngine::default();
    let start = Instant::now();
    let frame = |ms| AnimationMutation::BeginFrame {
        source_id: 1,
        begin_frame_sequence: ms,
        frame_time: start + Duration::from_millis(ms),
    };
    install_effects(&mut engine, vec![fade_definition()]);
    engine.ApplyMutation(frame(0)).unwrap();
    finish_rendering(&mut engine, 100., true);
    NotifyAnimationTaskStart();
    // An outstanding frame callback keeps the clock locked between tasks.
    assert!(engine
        .UpdateAnimationTimingIfNeeded(&|| panic!("pending rAF"))
        .document
        .is_empty());
    engine.ApplyMutation(frame(100)).unwrap();
    finish_rendering(&mut engine, 200., false);
    let deadline = engine.NextServiceDeadline();

    NotifyAnimationTaskStart();
    // A document.timeline.currentTime read samples the clock, not the effect.
    let mut observed = None;
    engine.RunScriptAnimations(453., &mut |script| observed = script.TimelineCurrentTime(0));
    if WEB_ANIMATIONS_ENABLED {
        assert_eq!(observed, Some(449.99));
    }
    let output = engine.UpdateAnimationTimingIfNeeded(&|| 453.);
    assert!(output.effects.is_empty() && output.events.is_empty());
    let [DocumentMutation::ApplyStyleBatch(samples)] = output.document.as_slice() else {
        panic!("missing on-demand fade")
    };
    let value = samples[0].declarations[0].value.parse::<f64>().unwrap();
    assert!((value - 0.34999).abs() < 0.000001);
    assert!(engine
        .UpdateAnimationTimingIfNeeded(&|| panic!("same task"))
        .document
        .is_empty());
    engine.RunScriptAnimations(789., &mut |script| {
        assert_eq!(script.TimelineCurrentTime(0), observed);
    });
    // Servicing a delayed BeginFrame cannot rewind a predicted clock.
    assert!(engine
        .ApplyMutation(frame(300))
        .unwrap()
        .document
        .is_empty());
    finish_rendering(&mut engine, 400., false);
    assert_eq!(engine.NextServiceDeadline(), deadline);

    NotifyAnimationTaskStart();
    let output = engine.UpdateAnimationTimingIfNeeded(&|| 1230.);
    assert!(!output.document.is_empty());
    assert!(output.events.is_empty() && output.effects.is_empty());
    assert_eq!(engine.NextServiceDeadline(), deadline);
    let end = engine.ApplyMutation(frame(1200)).unwrap();
    assert_eq!(
        end.events
            .iter()
            .filter(|e| e.event_type == "animationend")
            .count(),
        1
    );
    assert!(engine.ApplyMutation(frame(1300)).unwrap().events.is_empty());
    engine.RunCSSAnimationObjects(&mut |objects| {
        let id = objects.Objects()[0].id;
        assert_eq!(objects.CurrentTime(id), Some(1000.));
        assert_eq!(objects.StartTime(id), Some(100.));
    });
}

#[test]
fn composited_opacity_updates_document_samples_without_requesting_every_frame() {
    use compositor_animations::{CompositorAnimationBinding, CompositorTargetProperty};
    use scroll_animation::TimeTicks;
    use std::time::Duration;

    let mut engine = AnimationEngine::default();
    let start = Instant::now();
    let frame = |ms| AnimationMutation::BeginFrame {
        source_id: 1,
        begin_frame_sequence: ms,
        frame_time: start + Duration::from_millis(ms),
    };
    install_effects(&mut engine, vec![fade_definition()]);
    engine.ApplyMutation(frame(0)).unwrap();
    let binding = CompositorAnimationBinding {
        node_id: 7,
        property: CompositorTargetProperty::Opacity,
        element_id: 17,
        reference_box: None,
        is_for_svg_child: false,
        composited: true,
    };
    let model = engine
        .PlanCompositorAnimationStarts(&[binding], &|_| TimeTicks::default())
        .pop()
        .expect("opacity must run on the compositor");
    engine.DidStartAnimationOnCompositor(model.key, model.property, model.installation);

    for (ms, expected) in [(500, 0.5), (1100, 1.0)] {
        let output = engine.ApplyMutation(frame(ms)).unwrap();
        assert!(output.effects.is_empty());
        let [DocumentMutation::ApplyStyleBatch(samples)] = output.document.as_slice() else {
            panic!("expected updated animation style at {ms} ms")
        };
        let declaration = &samples[0].declarations[0];
        assert_eq!(declaration.property, "opacity");
        assert_eq!(declaration.value.parse::<f64>().unwrap(), expected);
        assert_eq!(engine.NextServiceDeadline().is_some(), ms < 1000);
    }
}

fn transition_property(
    property: PropertyHandle,
    from: &str,
    to: &str,
    delay: f64,
) -> CSSTransitionPropertyUpdate {
    CSSTransitionPropertyUpdate {
        property,
        before: from.into(),
        after: to.into(),
        timing: Some(CSSTransitionTiming {
            delay,
            duration: 1.,
            easing: CSSTimingFunction::Linear,
        }),
        allow_discrete: false,
    }
}

fn transition_update(properties: Vec<CSSTransitionPropertyUpdate>) -> AnimationMutation {
    AnimationMutation::ApplyCSSAnimationUpdate(CSSAnimationUpdate {
        elements: Vec::new(),
        transitions: vec![ElementCSSTransitionUpdate {
            node_id: 7,
            listed_properties: None,
            properties,
        }],
    })
}

fn opacity_transition() -> AnimationMutation {
    transition_update(vec![transition_property(
        PropertyHandle::CSSProperty(CSSPropertyID::kOpacity, "opacity"),
        "0",
        "1",
        0.,
    )])
}

#[test]
fn removing_transition_property_cancels_in_running_table_order() {
    use CSSPropertyID::*;
    // Both properties start at bucket 1. With the opposite insertion
    // order the two cancel events must also reverse (Chrome 154.0.8026.0).
    for reverse in [false, true] {
        let mut engine = AnimationEngine::default();
        let mut properties = vec![
            transition_property(
                PropertyHandle::CSSProperty(kOpacity, "opacity"),
                "0",
                "1",
                0.,
            ),
            transition_property(
                PropertyHandle::CSSProperty(kBorderTopWidth, "border-top-width"),
                "1px",
                "2px",
                0.,
            ),
        ];
        if reverse {
            properties.reverse();
        }
        let expected = properties
            .iter()
            .map(|p| p.property.Name().to_owned())
            .collect::<Vec<_>>();
        engine.ApplyMutation(transition_update(properties)).unwrap();
        let output = engine
            .ApplyMutation(AnimationMutation::ApplyCSSAnimationUpdate(
                CSSAnimationUpdate {
                    elements: Vec::new(),
                    transitions: vec![ElementCSSTransitionUpdate {
                        node_id: 7,
                        listed_properties: Some(Vec::new()),
                        properties: Vec::new(),
                    }],
                },
            ))
            .unwrap();
        let cancelled = output
            .events
            .into_iter()
            .filter(|e| e.event_type == "transitioncancel")
            .map(|e| match e.detail {
                CSSAnimationEventDetail::Transition { property_name, .. } => property_name,
                _ => unreachable!(),
            })
            .collect::<Vec<_>>();
        assert_eq!(cancelled, expected);
    }
}

#[test]
fn new_transitions_queue_initial_events_before_composite_order_sampling() {
    use CSSPropertyID::*;
    let mut engine = AnimationEngine::default();
    let start = Instant::now();
    let frame = |ms| AnimationMutation::BeginFrame {
        source_id: 1,
        begin_frame_sequence: ms,
        frame_time: start + std::time::Duration::from_millis(ms),
    };
    let names = |output: AnimationOutput, event_type: &str| {
        output
            .events
            .into_iter()
            .filter(|e| e.event_type == event_type)
            .map(|e| match e.detail {
                CSSAnimationEventDetail::Transition { property_name, .. } => property_name,
                _ => unreachable!(),
            })
            .collect::<Vec<_>>()
    };
    engine.ApplyMutation(frame(0)).unwrap();
    let property = |id, name, from, to| {
        transition_property(PropertyHandle::CSSProperty(id, name), from, to, 0.25)
    };
    let update = transition_update(vec![
        property(kColor, "color", "rgb(0, 0, 0)", "rgb(255, 255, 255)"),
        property(kHeight, "height", "10px", "20px"),
        property(
            kTransform,
            "transform",
            "translateX(0px)",
            "translateX(10px)",
        ),
        property(kOpacity, "opacity", "1", "0.5"),
    ]);
    let first = engine.ApplyMutation(update).unwrap();
    // Chrome 154.0.8026.0, the pinned property IDs. The fourth entry
    // triggers HashTable::Expand. The initial phase has backwards fill.
    assert_eq!(
        names(first, "transitionrun"),
        ["height", "opacity", "color", "transform"]
    );
    assert!(engine.ApplyMutation(frame(100)).unwrap().events.is_empty());
    let composite = ["color", "height", "opacity", "transform"];
    assert_eq!(
        names(engine.ApplyMutation(frame(250)).unwrap(), "transitionstart"),
        composite
    );
    assert_eq!(
        names(engine.ApplyMutation(frame(1250)).unwrap(), "transitionend"),
        composite
    );
}

#[test]
fn transition_shares_property_flags_and_releases_its_model_at_end() {
    use compositor_animation::gfx_keyframe_model::LimitDirection;
    use compositor_animation::keyframe_model::{CompositorAnimationCurve, FillMode};
    use compositor_animations::{
        CompositorAnimationBinding, CompositorTargetProperty, PropertyAnimationMutation,
    };
    use scroll_animation::{TimeDelta, TimeTicks};
    use std::time::Duration;
    let mut engine = AnimationEngine::default();
    let start = Instant::now();
    let frame = |ms| AnimationMutation::BeginFrame {
        source_id: 1,
        begin_frame_sequence: ms,
        frame_time: start + Duration::from_millis(ms),
    };
    engine.ApplyMutation(frame(0)).unwrap();
    let mut fade = fade_definition();
    fade.timing.play_state = CSSPlayState::Paused;
    install_effects(&mut engine, vec![fade]);
    let update = engine
        .ApplyMutation(transition_update(vec![transition_property(
            PropertyHandle::CSSProperty(CSSPropertyID::kTransform, "transform"),
            "translate3d(-100px, 0px, 0px)",
            "translate3d(-300px, 0px, 0px)",
            -0.25,
        )]))
        .unwrap();
    let check_flags = |output: &AnimationOutput, transform| {
        assert!(output.document.iter().any(|mutation| matches!(mutation,
            DocumentMutation::SetPropertyFlags(flags)
                if flags.as_slice() == [AnimationPropertyFlags { node_id: 7, transform, opacity: true }]
        )));
    };
    check_flags(&update, true);
    let binding = CompositorAnimationBinding {
        node_id: 7,
        property: CompositorTargetProperty::Transform,
        element_id: 17,
        reference_box: None,
        is_for_svg_child: false,
        composited: true,
    };
    let model = engine
        .PlanCompositorAnimationStarts(&[binding], &|_| TimeTicks::default())
        .pop()
        .expect("install the transition on its transform node");
    let PropertyAnimationMutation::Install {
        curve: CompositorAnimationCurve::Transform(curve),
        fill_mode,
        start_delay,
        ..
    } = model.mutation
    else {
        panic!("missing transition curve")
    };
    assert_eq!(fill_mode, FillMode::BACKWARDS);
    assert_eq!(start_delay, TimeDelta::Microseconds(-250_000));
    assert_eq!(
        curve.GetValue(TimeDelta::Microseconds(500_000), LimitDirection::RIGHT),
        vec![TransformOperation::Translate {
            x: -200.,
            y: 0.,
            z: 0.
        }]
    );
    engine.DidStartAnimationOnCompositor(model.key, model.property, model.installation);
    let middle = engine.ApplyMutation(frame(250)).unwrap();
    assert!(middle.effects.is_empty());
    assert!(engine.NextServiceDeadline().is_some());
    assert!(middle
        .document
        .iter()
        .any(|m| matches!(m, DocumentMutation::ApplyStyleBatch(_))));
    let end = engine.ApplyMutation(frame(750)).unwrap();
    check_flags(&end, false);
    assert_eq!(
        end.events
            .iter()
            .filter(|e| e.event_type == "transitionend")
            .count(),
        1
    );
    assert!(engine.NextServiceDeadline().is_none());
    assert!(!engine.HasCompositorAnimation(7, binding.property));
    assert!(
        matches!(engine.TakeCompositorAnimationRemovals().as_slice(),
        [PropertyAnimationMutation::Remove { identity }] if *identity == model.installation.identity)
    );
    assert!(engine
        .PlanCompositorAnimationStarts(&[binding], &|_| TimeTicks::default())
        .is_empty());
    assert!(engine.ApplyMutation(frame(800)).unwrap().events.is_empty());
}

#[test]
fn transition_script_changes_replace_the_model_and_conflicts_return_to_main() {
    use compositor_animations::{
        CompositorAnimationBinding, CompositorTargetProperty, PropertyAnimationMutation,
    };
    use scroll_animation::TimeTicks;
    let mut engine = AnimationEngine::default();
    let start = Instant::now();
    let frame = |ms| AnimationMutation::BeginFrame {
        source_id: 1,
        begin_frame_sequence: ms,
        frame_time: start + std::time::Duration::from_millis(ms),
    };
    engine.ApplyMutation(frame(0)).unwrap();
    engine.ApplyMutation(opacity_transition()).unwrap();
    let binding = CompositorAnimationBinding {
        node_id: 7,
        property: CompositorTargetProperty::Opacity,
        element_id: 17,
        reference_box: None,
        is_for_svg_child: false,
        composited: true,
    };
    let clock = |_: Instant| TimeTicks::default();
    let model = engine
        .PlanCompositorAnimationStarts(&[binding], &clock)
        .pop()
        .unwrap();
    engine.DidStartAnimationOnCompositor(model.key, model.property, model.installation);
    engine.ApplyMutation(frame(250)).unwrap();
    engine.RunCSSAnimationObjects(&mut |objects| objects.Pause(model.key.effect_id).unwrap());
    engine.UpdateCompositorAnimations(&clock);
    assert!(matches!(
        engine.TakeCompositorAnimationReplacements().as_slice(),
        [PropertyAnimationMutation::Install {
            hold_time: Some(_),
            ..
        }]
    ));
    engine.RunCSSAnimationObjects(&mut |objects| objects.Play(model.key.effect_id).unwrap());
    engine.UpdateCompositorAnimations(&clock);
    assert!(matches!(
        engine.TakeCompositorAnimationReplacements().as_slice(),
        [PropertyAnimationMutation::Install {
            hold_time: None,
            ..
        }]
    ));
    install_effects(&mut engine, vec![fade_definition()]);
    engine.UpdateCompositorAnimations(&clock);
    assert_eq!(engine.TakeCompositorAnimationRemovals().len(), 1);
    assert!(engine
        .PlanCompositorAnimationStarts(&[binding], &clock)
        .is_empty());
    assert!(!engine.ApplyMutation(frame(350)).unwrap().effects.is_empty());
    engine.RunCSSAnimationObjects(&mut |objects| objects.Cancel(model.key.effect_id).unwrap());
    let fade = engine
        .PlanCompositorAnimationStarts(&[binding], &clock)
        .pop()
        .unwrap();
    assert_ne!(model.key, fade.key);
    assert_ne!(model.installation.identity, fade.installation.identity);
}

#[test]
fn hidden_transition_keeps_event_deadline_and_rebinds_when_painted() {
    use compositor_animations::{CompositorAnimationBinding, CompositorTargetProperty};
    use scroll_animation::TimeTicks;
    let mut engine = AnimationEngine::default();
    let start = Instant::now();
    let frame = |ms| AnimationMutation::BeginFrame {
        source_id: 1,
        begin_frame_sequence: ms,
        frame_time: start + std::time::Duration::from_millis(ms),
    };
    engine.ApplyMutation(frame(0)).unwrap();
    engine.ApplyMutation(opacity_transition()).unwrap();
    let mut binding = CompositorAnimationBinding {
        node_id: 7,
        property: CompositorTargetProperty::Opacity,
        element_id: 17,
        reference_box: None,
        is_for_svg_child: false,
        composited: false,
    };
    let clock = |_: Instant| TimeTicks::default();
    assert!(engine
        .PlanCompositorAnimationStarts(&[binding], &clock)
        .is_empty());
    assert!(!engine.HasCompositorAnimation(7, binding.property));
    let hidden = engine.ApplyMutation(frame(250)).unwrap();
    assert!(hidden.effects.is_empty());
    assert!(engine.NextServiceDeadline().is_some());
    binding.composited = true;
    let model = engine
        .PlanCompositorAnimationStarts(&[binding], &clock)
        .pop()
        .unwrap();
    engine.DidStartAnimationOnCompositor(model.key, model.property, model.installation);
    assert!(engine.HasCompositorAnimation(7, binding.property));
    binding.composited = false;
    assert!(engine
        .PlanCompositorAnimationStarts(&[binding], &clock)
        .is_empty());
    assert_eq!(engine.TakeCompositorAnimationRemovals().len(), 1);
    assert!(!engine.HasCompositorAnimation(7, binding.property));
    let end = engine.ApplyMutation(frame(1000)).unwrap();
    assert!(end
        .events
        .iter()
        .any(|event| event.event_type == "transitionend"));
    assert!(engine.NextServiceDeadline().is_none());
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
    engine.ApplyMutation(opacity_transition()).unwrap();
    let first = engine.ImageSample();
    finish_rendering(&mut engine, 0., false);
    NotifyAnimationTaskStart();
    let sample = engine.UpdateAnimationTimingIfNeeded(&|| 251.);
    assert!(sample.events.is_empty() && sample.effects.is_empty());
    assert!(!engine.MatchesImageSample(&first));
    engine.RunCSSAnimationObjects(&mut |objects| {
        let id = objects.Objects()[0].id;
        assert!((objects.CurrentTime(id).unwrap() - 249.99).abs() < 1e-9);
    });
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

fn scroll_definition(node_id: u64) -> CSSAnimationDefinition {
    let frame = |offset: f64| CSSKeyframe {
        offset,
        declarations: vec![CSSDeclaration {
            property: "margin-left".into(),
            value: format!("{}px", offset * 100.0),
            important: false,
        }],
    };
    CSSAnimationDefinition {
        key: CSSAnimationKey {
            node_id,
            list_index: 0,
        },
        name: "move".into(),
        timeline: CSSAnimationTimeline::Scroll {
            source: ScrollTimelineSource {
                node_id: 1,
                axis: style_values::TimelineAxis::kBlock,
                scroller: style_values::TimelineScroller::kRoot,
                view_inset: None,
            },
            range_start: Some(AnimationRangeOffset {
                name: style_values::TimelineNamedRange::kNone,
                offset: foundation::Length::Fixed(25.0),
            }),
            range_end: Some(AnimationRangeOffset {
                name: style_values::TimelineNamedRange::kNone,
                offset: foundation::Length::Percent(75.0),
            }),
            auto_duration: true,
        },
        timing: CSSAnimationTiming {
            delay: 0.0,
            duration: 0.0,
            iterations: 1.0,
            direction: CSSPlaybackDirection::Normal,
            fill: CSSFillMode::Both,
            play_state: CSSPlayState::Running,
            easing: CSSTimingFunction::Linear,
        },
        keyframes: vec![frame(0.0), frame(1.0)],
    }
}

fn install_effects(
    engine: &mut AnimationEngine,
    definitions: Vec<CSSAnimationDefinition>,
) -> AnimationOutput {
    let elements = definitions
        .into_iter()
        .map(|definition| ElementCSSAnimationUpdate {
            node_id: definition.key.node_id,
            animations: vec![definition],
        })
        .collect();
    engine
        .ApplyMutation(AnimationMutation::ApplyCSSAnimationUpdate(
            CSSAnimationUpdate {
                elements,
                ..Default::default()
            },
        ))
        .unwrap()
}

fn snapshot(engine: &mut AnimationEngine, current: f64, extent: f64) -> AnimationOutput {
    let output = engine
        .ApplyMutation(AnimationMutation::UpdateScrollTimelines(vec![Some(
            ScrollTimelineSnapshot { current, extent, view: None },
        )]))
        .unwrap();
    assert!(
        output.effects.is_empty(),
        "scroll progress must not schedule a document tick"
    );
    output
}

fn margin(output: &AnimationOutput, target: u64) -> Option<f64> {
    output.document.iter().find_map(|mutation| {
        let DocumentMutation::ApplyStyleBatch(batch) = mutation else {
            return None;
        };
        let sample = batch.iter().find(|v| v.node_id == target)?;
        let value = &sample.declarations.first()?.value;
        value.strip_suffix("px")?.parse::<f64>().ok()
    })
}

#[test]
fn shared_scroll_snapshot_reverses_resizes_and_clears_inactive_effects() {
    let mut engine = AnimationEngine::default();
    let mut reverse = scroll_definition(8);
    reverse.timing.direction = CSSPlaybackDirection::Reverse;
    let initial = install_effects(&mut engine, vec![scroll_definition(7), reverse]);
    assert!(initial.document.is_empty());
    assert_eq!(engine.ScrollTimelineSources().len(), 1);
    assert!(engine.CompositorCandidates().is_empty());
    let first = snapshot(&mut engine, 25.0, 100.0);
    let needs_service = |x, extent| {
        engine.ShouldScheduleScrollTimelineService(&[Some(ScrollTimelineSnapshot {
            current: x,
            extent,
            view: None,
        })])
    };
    assert!(!needs_service(25.0, 100.0));
    assert!(!needs_service(25.0, 125.0));
    assert!(needs_service(26.0, 100.0));
    assert!(needs_service(26.0, 100.0), "a query cannot consume the snapshot");
    assert!(needs_service(0.0, 0.0));
    assert_eq!(margin(&first, 7), Some(0.0));
    assert_eq!(margin(&first, 8), Some(100.0));
    assert_eq!(margin(&snapshot(&mut engine, 50.0, 100.0), 7), Some(50.0));
    assert!(snapshot(&mut engine, 50.0, 100.0).document.is_empty());
    assert_eq!(margin(&snapshot(&mut engine, 75.0, 100.0), 7), Some(100.0));
    assert_eq!(margin(&snapshot(&mut engine, 75.0, 200.0), 7), Some(40.0));
    assert_eq!(margin(&snapshot(&mut engine, 0.0, 100.0), 7), Some(0.0));
    let cleared = snapshot(&mut engine, 0.0, 0.0);
    assert_eq!(cleared.document.len(), 2);
    assert!(cleared.document.iter().all(|m| matches!(
        m, DocumentMutation::ApplyStyleBatch(samples) if samples[0].declarations.is_empty()
    )));
    assert!(engine.NextServiceDeadline().is_none());
}

#[test]
fn scroll_uses_normalized_delay_and_only_includes_aligned_endpoints() {
    let mut engine = AnimationEngine::default();
    let mut explicit = scroll_definition(7);
    let CSSAnimationTimeline::Scroll {
        range_start,
        range_end,
        auto_duration,
        ..
    } = &mut explicit.timeline
    else {
        unreachable!()
    };
    *range_start = None;
    *range_end = None;
    *auto_duration = false;
    explicit.timing.duration = 2.0;
    explicit.timing.delay = 2.0;
    explicit.timing.fill = CSSFillMode::None;
    let mut inside = scroll_definition(8);
    inside.timing.fill = CSSFillMode::None;
    install_effects(&mut engine, vec![explicit, inside]);
    let mid = snapshot(&mut engine, 50.0, 100.0);
    assert_eq!(margin(&mid, 7), Some(0.0));
    assert_eq!(margin(&mid, 8), Some(50.0));
    let last = snapshot(&mut engine, 75.0, 100.0);
    assert!((margin(&last, 7).unwrap() - 50.0).abs() < 1e-10);
    assert_eq!(margin(&last, 8), None);
    assert_eq!(margin(&snapshot(&mut engine, 100.0, 100.0), 7), Some(100.0));
}

#[test]
fn scroll_samples_do_not_advance_the_document_or_replace_a_recomputed_effect() {
    use std::time::Duration;
    let mut engine = AnimationEngine::default();
    let start = Instant::now();
    let frame = |ms: u64| AnimationMutation::BeginFrame {
        source_id: 1,
        begin_frame_sequence: ms,
        frame_time: start + Duration::from_millis(ms),
    };
    engine.ApplyMutation(frame(0)).unwrap();
    let mut running = scroll_definition(7);
    running.timeline = CSSAnimationTimeline::Document;
    running.timing.duration = 1.0;
    let mut scroll = scroll_definition(8);
    scroll.timing.easing = CSSTimingFunction::CubicBezier([0.25, 0.1, 0.25, 1.0]);
    let mut middle = scroll.keyframes[1].clone();
    middle.offset = 0.5;
    middle.declarations[0].value = "80px".into();
    scroll.keyframes.insert(1, middle);
    install_effects(&mut engine, vec![running, scroll.clone()]);
    let quarter = snapshot(&mut engine, 37.5, 100.0);
    // Each keyframe interval uses its own timing function.
    assert!((margin(&quarter, 8).unwrap() - 64.1923).abs() < 0.0001);
    assert!(margin(&quarter, 7).is_none());
    let elapsed = engine.ApplyMutation(frame(500)).unwrap();
    assert_eq!(margin(&elapsed, 7), Some(50.0));
    assert!(margin(&elapsed, 8).is_none());
    let middle = snapshot(&mut engine, 50.0, 100.0);
    assert_eq!(margin(&middle, 8), Some(80.0));
    scroll.keyframes[1].declarations[0].value = "60px".into();
    let updated = install_effects(&mut engine, vec![scroll]);
    assert_eq!(margin(&updated, 8), Some(60.0));
    assert!(updated.events.is_empty());
    assert!(engine.for_document().ScrollTimelineSources().is_empty());
}
