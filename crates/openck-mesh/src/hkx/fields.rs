//! Behavior object fields: names, kinds, places (docs/formats/hkx.md#поля). SE files have no class descriptions:
//! layouts
//! follow open Havok descriptions (knowledge), checked on all game files (tests/fields.rs).

use crate::hkx::{Error, Result, View};
use openck_lang::pick;

/// Field kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bool,
    I8,
    I16,
    U16,
    I32,
    U32,
    F32,
    /// Four numbers.
    Vec4,
    Text,
    /// A pointer to an object.
    Ref,
    Floats,
    Shorts,
    Ints,
    Vecs,
    Refs,
    /// An array of struct rows: fields per [`row`].
    Rows,
}

impl Kind {
    /// Size and alignment.
    pub fn size(self) -> (usize, usize) {
        match self {
            Kind::Bool | Kind::I8 => (1, 1),
            Kind::I16 | Kind::U16 => (2, 2),
            Kind::I32 | Kind::U32 | Kind::F32 => (4, 4),
            Kind::Vec4 => (16, 16),
            Kind::Text | Kind::Ref => (8, 8),
            _ => (16, 8),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: &'static str,
    pub at: usize,
    pub kind: Kind,
}

/// Field value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f32),
    Vec4([f32; 4]),
    Text(String),
    /// Where it points: section and place.
    Ref(Option<(usize, usize)>),
    Floats(Vec<f32>),
    Ints(Vec<i64>),
    Vecs(Vec<[f32; 4]>),
    Refs(Vec<Option<(usize, usize)>>),
    /// How many rows.
    Rows(usize),
}

/// The class base: what lies before its own fields.
const REFERENCED: &str = "";
const BINDABLE: &str = "@16 variableBindingSet:r";
const NODE: &str = "@16 variableBindingSet:r @56 name:t @72";
const MODIFIER: &str = "@16 variableBindingSet:r @56 name:t @72 enable:b @80";
const CHILD: &str = "@72 referencePoseWeightThreshold:f blendParameter:f minCyclicBlendParameter:f maxCyclicBlendParameter:f indexOfSyncMasterChild:s flags:s subtractLastChild:b @96 children:R";

/// Classes: name, base, own fields. `@N` is the position; otherwise a field goes after the previous one with alignment.
/// An
/// event is a number and a payload.
const CLASSES: &[(&str, &str, &str)] = &[
    ("hkbStateMachine", NODE, "eventToSendWhenStateOrTransitionChanges.id:i @80 eventToSendWhenStateOrTransitionChanges.payload:r @96 startStateChooser:r @104 startStateId:i returnToPreviousStateEventId:i randomTransitionEventId:i transitionToNextHigherStateEventId:i transitionToNextLowerStateEventId:i syncVariableIndex:i currentStateId:i wrapAroundStateId:b maxSimultaneousTransitions:c startStateMode:c selfTransitionMode:c @144 states:R wildcardTransitions:r"),
    ("hkbStateMachineStateInfo", BINDABLE, "@64 enterNotifyEvents:r exitNotifyEvents:r transitions:r generator:r name:t stateId:i probability:f enable:b"),
    ("hkbStateMachineTransitionInfoArray", REFERENCED, "@16 transitions:*"),
    ("hkbStateMachineEventPropertyArray", REFERENCED, "@16 events:*"),
    ("hkbClipGenerator", NODE, "animationName:t triggers:r cropStartAmountLocalTime:f cropEndAmountLocalTime:f startTime:f playbackSpeed:f enforcedDuration:f userControlledTimeFraction:f animationBindingIndex:s mode:c flags:c"),
    ("hkbClipTriggerArray", REFERENCED, "@16 triggers:*"),
    ("hkbBlenderGenerator", NODE, CHILD),
    ("hkbPoseMatchingGenerator", NODE, "@72 referencePoseWeightThreshold:f blendParameter:f minCyclicBlendParameter:f maxCyclicBlendParameter:f indexOfSyncMasterChild:s flags:s subtractLastChild:b @96 children:R @160 worldFromModelRotation:v blendSpeed:f minSpeedToSwitch:f minSwitchTimeNoError:f minSwitchTimeFullError:f startPlayingEventId:i startMatchingEventId:i rootBoneIndex:s otherBoneIndex:s anotherBoneIndex:s pelvisIndex:s mode:c"),
    ("hkbBlenderGeneratorChild", BINDABLE, "@48 generator:r boneWeights:r weight:f worldFromModelWeight:f"),
    ("hkbManualSelectorGenerator", NODE, "generators:R selectedGeneratorIndex:c currentGeneratorIndex:c"),
    ("hkbModifierGenerator", NODE, "modifier:r generator:r"),
    ("hkbModifierList", MODIFIER, "modifiers:R"),
    ("hkbBehaviorReferenceGenerator", NODE, "behaviorName:t"),
    ("hkbReferencePoseGenerator", NODE, ""),
    ("hkbBlendingTransitionEffect", NODE, "selfTransitionMode:c eventMode:c duration:f toGeneratorStartTimeFraction:f flags:u endMode:c blendCurve:c"),
    ("hkbVariableBindingSet", REFERENCED, "@16 bindings:* indexOfBindingToEnable:i"),
    ("hkbBoneWeightArray", BINDABLE, "@48 boneWeights:F"),
    ("hkbBoneIndexArray", BINDABLE, "@48 boneIndices:S"),
    ("hkbVariableValueSet", REFERENCED, "@16 wordVariableValues:I quadVariableValues:V variantVariableValues:R"),
    ("hkbExpressionDataArray", REFERENCED, "@16 expressionsData:*"),
    ("hkbExpressionCondition", REFERENCED, "@16 expression:t"),
    ("hkbStringCondition", REFERENCED, "@16 conditionString:t"),
    ("hkbStringEventPayload", REFERENCED, "@16 data:t"),
    ("hkbEventRangeDataArray", REFERENCED, "@16 eventData:*"),
    ("hkbEvaluateExpressionModifier", MODIFIER, "expressions:r"),
    ("hkbEventDrivenModifier", MODIFIER, "modifier:r activateEventId:i deactivateEventId:i activeByDefault:b"),
    ("hkbEventsFromRangeModifier", MODIFIER, "inputValue:f lowerBound:f eventRanges:r"),
    ("hkbTimerModifier", MODIFIER, "alarmTimeSeconds:f @88 alarmEvent.id:i @96 alarmEvent.payload:r"),
    ("hkbKeyframeBonesModifier", MODIFIER, "keyframeInfo:* keyframedBonesList:r"),
    ("hkbGetUpModifier", MODIFIER, "groundNormal:v duration:f alignWithGroundDuration:f rootBoneIndex:s otherBoneIndex:s anotherBoneIndex:s"),
    ("hkbRotateCharacterModifier", MODIFIER, "degreesPerSecond:f speedMultiplier:f axisOfRotation:v"),
    ("hkbDampingModifier", MODIFIER, "kP:f kI:f kD:f enableScalarDamping:b enableVectorDamping:b rawValue:f dampedValue:f rawVector:v dampedVector:v vecErrorSum:v vecPreviousError:v errorSum:f previousError:f"),
    ("hkbTwistModifier", MODIFIER, "axisOfRotation:v twistAngle:f startBoneIndex:s endBoneIndex:s setAngleMethod:c rotationAxisCoordinates:c isAdditive:b"),
    ("hkbTransformVectorModifier", MODIFIER, "rotation:v translation:v vectorIn:v vectorOut:v rotateOnly:b inverse:b computeOnActivate:b computeOnModify:b"),
    ("hkbPoweredRagdollControlsModifier", MODIFIER, "maxForce:f tau:f damping:f proportionalRecoveryVelocity:f constantRecoveryVelocity:f @112 bones:r poseMatchingBone0:s poseMatchingBone1:s poseMatchingBone2:s mode:c @128 boneWeights:r"),
    ("hkbRigidBodyRagdollControlsModifier", MODIFIER, "hierarchyGain:f velocityDamping:f accelerationGain:f velocityGain:f positionGain:f positionMaxLinearVelocity:f positionMaxAngularVelocity:f snapGain:f snapMaxLinearVelocity:f snapMaxAngularVelocity:f snapMaxLinearDistance:f snapMaxAngularDistance:f durationToBlend:f @144 bones:r"),
    ("BSIsActiveModifier", MODIFIER, "bIsActive0:b bInvertActive0:b bIsActive1:b bInvertActive1:b bIsActive2:b bInvertActive2:b bIsActive3:b bInvertActive3:b bIsActive4:b bInvertActive4:b"),
    ("BGSGamebryoSequenceGenerator", NODE, "pSequence:t eBlendModeFunction:c fPercent:f"),
    ("BSSynchronizedClipGenerator", NODE, "@80 pClipGenerator:r SyncAnimPrefix:t bSyncClipIgnoreMarkPlacement:b fGetToMarkTime:f fMarkErrorThreshold:f bLeadCharacter:b bReorientSupportChar:b bApplyMotionFromRoot:b"),
    ("BSiStateTaggingGenerator", NODE, "@80 pDefaultGenerator:r iStateToSetAs:i iPriority:i"),
    ("BSCyclicBlendTransitionGenerator", NODE, "@80 pBlenderGenerator:r EventToFreezeBlendValue.id:i @96 EventToFreezeBlendValue.payload:r EventToCrossBlend.id:i @112 EventToCrossBlend.payload:r fBlendParameter:f fTransitionDuration:f eBlendCurve:c"),
    ("BSBoneSwitchGenerator", NODE, "@80 pDefaultGenerator:r ChildrenA:R"),
    ("BSBoneSwitchGeneratorBoneData", BINDABLE, "@48 pGenerator:r spBoneWeight:r"),
    ("BSOffsetAnimationGenerator", NODE, "@80 pDefaultGenerator:r @96 pOffsetClipGenerator:r fOffsetVariable:f fOffsetRangeStart:f fOffsetRangeEnd:f"),
    ("BSLookAtModifier", MODIFIER, "lookAtTarget:b bones:* eyeBones:* limitAngleDegrees:f limitAngleThresholdDegrees:f continueLookOutsideOfLimit:b onGain:f offGain:f useBoneGains:b targetLocation:v targetOutsideLimits:b @168 targetOutOfLimitEvent.id:i @176 targetOutOfLimitEvent.payload:r lookAtCamera:b lookAtCameraX:f lookAtCameraY:f lookAtCameraZ:f"),
    ("BSDirectAtModifier", MODIFIER, "directAtTarget:b sourceBoneIndex:s startBoneIndex:s endBoneIndex:s limitHeadingDegrees:f limitPitchDegrees:f offsetHeadingDegrees:f offsetPitchDegrees:f onGain:f offGain:f targetLocation:v userInfo:w directAtCamera:b directAtCameraX:f directAtCameraY:f directAtCameraZ:f active:b currentHeadingOffset:f currentPitchOffset:f"),
    ("BSEventOnDeactivateModifier", MODIFIER, "event.id:i @88 event.payload:r"),
    ("BSEventEveryNEventsModifier", MODIFIER, "eventToCheckFor.id:i @88 eventToCheckFor.payload:r eventToSend.id:i @104 eventToSend.payload:r numberOfEventsBeforeSend:c minimumNumberOfEventsBeforeSend:c randomizeNumberOfEvents:b"),
    ("BSEventOnFalseToTrueModifier", MODIFIER, "bEnableEvent1:b bVariableToTest1:b @88 EventToSend1.id:i @96 EventToSend1.payload:r bEnableEvent2:b bVariableToTest2:b @112 EventToSend2.id:i @120 EventToSend2.payload:r bEnableEvent3:b bVariableToTest3:b @136 EventToSend3.id:i @144 EventToSend3.payload:r"),
    ("BSRagdollContactListenerModifier", MODIFIER, "@88 contactEvent.id:i @96 contactEvent.payload:r bones:r"),
    ("BSSpeedSamplerModifier", MODIFIER, "state:i direction:f goalSpeed:f speedOut:f"),
    ("BSInterpValueModifier", MODIFIER, "source:f target:f result:f gain:f"),
    ("BSModifyOnceModifier", MODIFIER, "pOnActivateModifier:r @96 pOnDeactivateModifier:r"),
    ("BSTweenerModifier", MODIFIER, "tweenPosition:b tweenRotation:b useTweenDuration:b tweenDuration:f targetPosition:v targetRotation:v"),
    ("BSIStateManagerModifier", MODIFIER, "iStateVar:i stateData:*"),
    ("BSDecomposeVectorModifier", MODIFIER, "vector:v x:f y:f z:f w:f"),
    ("BSGetTimeStepModifier", MODIFIER, "timeStep:f"),
    ("BSTimerModifier", MODIFIER, "alarmTimeSeconds:f @88 alarmEvent.id:i @96 alarmEvent.payload:r resetAlarm:b"),
    ("BSPassByTargetTriggerModifier", MODIFIER, "targetPosition:v radius:f movementDirection:v triggerEvent.id:i @136 triggerEvent.payload:r"),
    ("BSLimbIKModifier", MODIFIER, "limitAngleDegrees:f currentAngle:f startBoneIndex:s endBoneIndex:s gain:f boneRadius:f castOffset:f"),
];

/// Rows of struct arrays: class, field, row size, row fields.
const ROWS: &[(&str, &str, usize, &str)] = &[
    ("hkbStateMachineTransitionInfoArray", "transitions", 72, "triggerInterval.enterEventId:i triggerInterval.exitEventId:i triggerInterval.enterTime:f triggerInterval.exitTime:f initiateInterval.enterEventId:i initiateInterval.exitEventId:i initiateInterval.enterTime:f initiateInterval.exitTime:f transition:r condition:r eventId:i toStateId:i fromNestedStateId:i toNestedStateId:i priority:s flags:u"),
    ("hkbStateMachineEventPropertyArray", "events", 16, "id:i @8 payload:r"),
    ("hkbClipTriggerArray", "triggers", 32, "localTime:f @8 event.id:i @16 event.payload:r relativeToEndOfClip:b acyclic:b isAnnotation:b"),
    ("hkbVariableBindingSet", "bindings", 40, "memberPath:t @28 variableIndex:i bitIndex:c bindingType:c"),
    ("hkbExpressionDataArray", "expressionsData", 24, "expression:t assignmentVariableIndex:i assignmentEventIndex:i eventMode:c"),
    ("hkbEventRangeDataArray", "eventData", 32, "upperBound:f @8 event.id:i @16 event.payload:r eventMode:c"),
    ("hkbKeyframeBonesModifier", "keyframeInfo", 48, "keyframedPosition:v keyframedRotation:v boneIndex:s isValid:b"),
    ("BSLookAtModifier", "bones", 64, "index:s @16 fwdAxisLS:v limitAngleDegrees:f onGain:f offGain:f enabled:b"),
    ("BSLookAtModifier", "eyeBones", 64, "index:s @16 fwdAxisLS:v limitAngleDegrees:f onGain:f offGain:f enabled:b"),
    ("BSIStateManagerModifier", "stateData", 16, "pStateMachine:r StateID:i iStateToSetAs:i"),
];

fn parse(text: &'static str, mut at: usize, out: &mut Vec<Field>) -> usize {
    for w in text.split_whitespace() {
        if let Some(n) = w.strip_prefix('@') {
            at = n.parse().unwrap_or(at);
            continue;
        }
        let Some((name, kind)) = w.split_once(':') else { continue };
        let kind = match kind {
            "b" => Kind::Bool,
            "c" => Kind::I8,
            "s" => Kind::I16,
            "u" => Kind::U16,
            "i" => Kind::I32,
            "w" => Kind::U32,
            "f" => Kind::F32,
            "v" => Kind::Vec4,
            "t" => Kind::Text,
            "r" => Kind::Ref,
            "F" => Kind::Floats,
            "S" => Kind::Shorts,
            "I" => Kind::Ints,
            "V" => Kind::Vecs,
            "R" => Kind::Refs,
            _ => Kind::Rows,
        };
        let (size, align) = kind.size();
        at = at.next_multiple_of(align);
        out.push(Field { name, at, kind });
        at += size;
    }
    at
}

/// Fields of a class; `None` means the class is not described.
pub fn of(class: &str) -> Option<Vec<Field>> {
    let (_, base, own) = CLASSES.iter().find(|c| c.0 == class)?;
    let mut out = Vec::new();
    let at = parse(base, 16, &mut out);
    parse(own, at, &mut out);
    Some(out)
}

/// Row size of a struct array and its fields.
pub fn row(class: &str, field: &str) -> Option<(usize, Vec<Field>)> {
    let (_, _, size, text) = ROWS.iter().find(|r| r.0 == class && r.1 == field)?;
    let mut out = Vec::new();
    parse(text, 0, &mut out);
    Some((*size, out))
}

pub fn classes() -> impl Iterator<Item = &'static str> {
    CLASSES.iter().map(|c| c.0)
}

fn place(v: Option<View>) -> Option<(usize, usize)> {
    v.map(|v| (v.section, v.at))
}

/// Read an object field (or a row field: `v` is the row start).
pub fn get(v: &View, f: &Field) -> Result<Value> {
    let vec4 = |v: &View, at: usize| -> Result<[f32; 4]> { Ok([v.f32(at)?, v.f32(at + 4)?, v.f32(at + 8)?, v.f32(at + 12)?]) };
    Ok(match f.kind {
        Kind::Bool => match v.bytes(f.at, 1)?[0] {
            0 => Value::Bool(false),
            1 => Value::Bool(true),
            _ => return Err(Error::Field(pick("a boolean that is neither 0 nor 1", "логическое не 0 и не 1"))),
        },
        Kind::I8 => Value::Int(i64::from(v.bytes(f.at, 1)?[0] as i8)),
        Kind::I16 => Value::Int(i64::from(v.i16(f.at)?)),
        Kind::U16 => Value::Int(i64::from(v.u16(f.at)?)),
        Kind::I32 => Value::Int(i64::from(v.u32(f.at)? as i32)),
        Kind::U32 => Value::Int(i64::from(v.u32(f.at)?)),
        Kind::F32 => Value::Float(v.f32(f.at)?),
        Kind::Vec4 => Value::Vec4(vec4(v, f.at)?),
        Kind::Text => Value::Text(v.text(f.at)?),
        Kind::Ref => Value::Ref(place(v.ptr(f.at))),
        Kind::Floats => {
            let (a, n) = v.array(f.at, 4)?;
            Value::Floats((0..n).map(|i| a.f32(4 * i)).collect::<Result<_>>()?)
        }
        Kind::Shorts => {
            let (a, n) = v.array(f.at, 2)?;
            Value::Ints((0..n).map(|i| Ok(i64::from(a.i16(2 * i)?))).collect::<Result<_>>()?)
        }
        Kind::Ints => {
            let (a, n) = v.array(f.at, 4)?;
            Value::Ints((0..n).map(|i| Ok(i64::from(a.u32(4 * i)? as i32))).collect::<Result<_>>()?)
        }
        Kind::Vecs => {
            let (a, n) = v.array(f.at, 16)?;
            Value::Vecs((0..n).map(|i| vec4(&a, 16 * i)).collect::<Result<_>>()?)
        }
        Kind::Refs => {
            let (a, n) = v.array(f.at, 8)?;
            Value::Refs((0..n).map(|i| place(a.ptr(8 * i))).collect())
        }
        Kind::Rows => Value::Rows(v.array(f.at, 1)?.1),
    })
}
