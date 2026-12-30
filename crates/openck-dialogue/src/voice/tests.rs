use super::*;

fn riff(kind: &[u8; 4], extra: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut body = kind.to_vec();
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&0x161u16.to_le_bytes());
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&44_100u32.to_le_bytes());
    fmt.extend_from_slice(&6_000u32.to_le_bytes());
    fmt.extend_from_slice(&2_230u16.to_le_bytes());
    fmt.extend_from_slice(&16u16.to_le_bytes());
    let mut chunks: Vec<(&[u8; 4], Vec<u8>)> = vec![(b"fmt ", fmt)];
    chunks.extend(extra.iter().cloned());
    for (id, d) in chunks {
        body.extend_from_slice(id);
        body.extend_from_slice(&(d.len() as u32).to_le_bytes());
        body.extend_from_slice(&d);
        if d.len() % 2 == 1 {
            body.push(0);
        }
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

#[test]
fn fuz_roundtrip() {
    let audio = riff(b"XWMA", &[(b"data", vec![0; 12_000])]);
    let f = Fuz::new(vec![1, 0, 0, 0, 9], audio.clone());
    let b = f.encode();
    assert_eq!(&b[..4], b"FUZE");
    assert_eq!(u32::from_le_bytes(b[8..12].try_into().unwrap()), 5);
    let back = Fuz::decode(&b).unwrap();
    assert_eq!(back, f);
    assert_eq!(back.encode(), b);
    assert_eq!(Fuz::decode(b"FUZX"), Err(Error::NotFuz));
    assert_eq!(Fuz::decode(&b[..14]), Err(Error::Eof("lip in the FUZ")));
}

#[test]
fn audio_header() {
    // An odd chunk is padded; dpds is the accumulated PCM bytes.
    let mut dpds = Vec::new();
    for x in [44_100u32 * 2, 44_100 * 4] {
        dpds.extend_from_slice(&x.to_le_bytes());
    }
    let b = riff(
        b"XWMA",
        &[
            (b"junk", vec![7; 3]),
            (b"dpds", dpds),
            (b"data", vec![0; 12_000]),
        ],
    );
    let a = Audio::parse(&b).unwrap();
    assert_eq!(a.kind, RiffKind::Xwma);
    assert_eq!((a.format, a.channels, a.sample_rate), (0x161, 1, 44_100));
    assert_eq!(a.data_len, 12_000);
    assert_eq!(a.decoded_len, Some(44_100 * 4));
    assert!((a.seconds() - 2.0).abs() < 1e-9);
    let w = Audio::parse(&riff(b"WAVE", &[(b"data", vec![0; 3_000])])).unwrap();
    assert!((w.seconds() - 0.5).abs() < 1e-9);
    assert_eq!(Audio::parse(b"RIFF\0\0\0\0WAVX"), Err(Error::NotRiff));
}

#[test]
fn names() {
    // Together no longer than 25: whole.
    assert_eq!(stem_prefix("VoicePowers", "Shout03"), "voicepowers_shout03");
    // Longer: the quest up to 10, the topic up to the remainder.
    assert_eq!(
        stem_prefix("DialogueWhiterunHouseBattleMaiden", "Topic01Long"),
        "dialoguewh_topic01long"
    );
    assert_eq!(
        stem_prefix("DA05", "DA05QuestingBeastWhatNow"),
        "da05_da05questingbeastwhat"
    );
    assert_eq!(
        stem_prefix("DialogueNarzulburMauhulakhYatul2", ""),
        "dialoguena_"
    );
    assert_eq!(
        shown_stem("MQ201Malborn", "MQ201MalbornPostQuestTopic", 0x0104_CBB4, 1),
        "MQ201Malbo_MQ201MalbornPos_0004CBB4_1"
    );
    assert_eq!(
        file_stem("DialogueGeneric", "", 0x0210_9C70, 1),
        "dialoguegeneric__00109c70_1"
    );
    assert_eq!(
        voice_path("Skyrim.esm", "MaleNord", "a_b_00000001_1", "fuz"),
        "sound\\voice\\skyrim.esm\\malenord\\a_b_00000001_1.fuz"
    );
}

#[test]
fn parse_paths() {
    let p =
        path::parse("Sound\\Voice\\Skyrim.esm\\MaleNord\\da16_da16erandur_0009fbf9_1.fuz").unwrap();
    assert_eq!(p.plugin, "skyrim.esm");
    assert_eq!(p.voice_type, "malenord");
    assert_eq!(p.prefix.as_deref(), Some("da16_da16erandur"));
    assert_eq!((p.info, p.response), (Some(0x9fbf9), Some(1)));
    assert_eq!(p.ext, "fuz");
    // Not following the pattern: the name is parsed, there is no number.
    let q = path::parse("sound/voice/skyrim.esm/malenord/x_0009fbf9_1_alt.fuz").unwrap();
    assert_eq!((q.info, q.prefix), (None, None));
    assert_eq!(q.stem, "x_0009fbf9_1_alt");
    assert!(path::parse("sound\\voice\\skyrim.esm\\x.fuz").is_none());
    assert!(path::parse("sound\\fx\\a\\b\\c.wav").is_none());
}
