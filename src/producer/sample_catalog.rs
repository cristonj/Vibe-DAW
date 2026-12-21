//! Verified CC0 recordings. Each ID resolves to a single pinned file.
//! Keep IDs stable across releases. See docs/samples.md for sources and tuning.

#[derive(Clone, Copy)]
pub(crate) struct Recording {
    pub id: &'static str,
    pub name: &'static str,
    pub tags: &'static str,
    pub root: Option<u8>,
    pub url: &'static str,
    pub source: &'static str,
    pub digest: &'static str,
}

const ELECTRIC: &str = "electric guitar clean picked sustain chord riff emo rock";
const SHORT: &str = "electric guitar staccato short muted tight rock";
const BASS: &str = "electric bass guitar pluck low rock groove";
const NYLON: &str = "acoustic guitar nylon classical pluck fingerstyle";
const PIANO: &str = "acoustic piano grand steinway keys";

macro_rules! catalog {
    ($(
        $source:literal, $base:literal, [$(
            ($id:literal, $label:literal, $tags:expr, $root:expr, $path:literal, $hash:literal),
        )+]
    )+) => {
        pub(super) static STARTERS: &[Recording] = &[
            $($(Recording {
                id: $id, name: $label, tags: $tags, root: $root,
                url: concat!("https://raw.githubusercontent.com/", $base, $path),
                source: $source, digest: $hash,
            },)+)+
        ];
    };
}

// Each row lists the ID, display name, search terms, sounding MIDI note,
// file within the collection and SHA-256 of the original bytes.
catalog! {
    "Karoryfer · Black and Green Guitars",
    "sfzinstruments/karoryfer.black-and-green-guitars/b3b3249d37dc977a1a297bd2dc053e6d9b6b805c/", [
        ("guitar-e2", "Electric guitar E2", ELECTRIC, Some(40),
            "Samples/black/ord/twang_e3_f_rr1.wav",
            "e5b4974650157e43ee5f87270c03d8070c69152f60c90281ead89a658eded5a4"),
        ("guitar-g2", "Electric guitar G2", ELECTRIC, Some(43),
            "Samples/black/ord/twang_g3_f_rr1.wav",
            "e4d8f9d13b585e58b05eb4558370958c0543f0665df8b43f757798f271fd48b0"),
        ("guitar-a2", "Electric guitar A2", ELECTRIC, Some(45),
            "Samples/black/ord/twang_a3_f_rr1.wav",
            "2284a0af11c31c0b2a745d13f300b1fed822a7bd0e280af692bc05d61d60aaac"),
        ("guitar-c3", "Electric guitar C3", ELECTRIC, Some(48),
            "Samples/black/ord/twang_c4_f_rr1.wav",
            "0cf4c535352c8d0c4c08445e874e1abad9639432ffb25f4309a502c455727d1b"),
        ("guitar-d3", "Electric guitar D3", ELECTRIC, Some(50),
            "Samples/black/ord/twang_d4_f_rr1.wav",
            "667b7306a76cbf16de60e55925bcb247fe2d759a9f71ac09c5b6670eee122518"),
        ("guitar-e3", "Electric guitar E3", ELECTRIC, Some(52),
            "Samples/black/ord/twang_e4_f_rr1.wav",
            "c09b3dbd5ef6e49290aad9be7172befbb619b265b8b6a38be4a3e0171c4f93dc"),
        ("guitar-g3", "Electric guitar G3", ELECTRIC, Some(55),
            "Samples/black/ord/twang_g4_f_rr1.wav",
            "914e0ff03516802d8ce8bb5af095a0229022320e4437c1f5362e23d9e0788d1f"),
        ("guitar-a3", "Electric guitar A3", ELECTRIC, Some(57),
            "Samples/black/ord/twang_a4_f_rr1.wav",
            "0e2ddc2b6213cb9d963a0e871404c5f55cf0e492c3ba0bdc674af57414827677"),
        ("guitar-c4", "Electric guitar C4", ELECTRIC, Some(60),
            "Samples/black/ord/twang_c5_f_rr1.wav",
            "a3778ef1c2434b200bb067e786838acd1af92bd481aa091ace4041c48077e99e"),
        ("guitar-e4", "Electric guitar E4", ELECTRIC, Some(64),
            "Samples/black/ord/twang_e5_f_rr1.wav",
            "f39dd9676815cb42ee64d7957217c831531c6c7265adab63b3a80f170488f75f"),
        ("guitar-g4", "Electric guitar G4", ELECTRIC, Some(67),
            "Samples/black/ord/twang_g5_f_rr1.wav",
            "4c47eedb20c8b65c02d619c7c0fa195ce5b02e8a2962a4e3565993ae79e30af8"),
        ("mute-e2", "Short guitar E2", SHORT, Some(40),
            "Samples/black/stac/staccato_e3_rr1.wav",
            "c30da4752057db3f0ceac4918787f507a4e07ef9fcd8790a087555ceb5545648"),
        ("mute-a2", "Short guitar A2", SHORT, Some(45),
            "Samples/black/stac/staccato_a3_rr1.wav",
            "19ba9226790536a6a81b0248003e7ac0df10f0b7e94f4d0bdadeaab12be0757e"),
        ("mute-e3", "Short guitar E3", SHORT, Some(52),
            "Samples/black/stac/staccato_e4_rr1.wav",
            "10f38740b779ebad35ba40bee4e209f2c800bab9402e46526b7240194e60ab99"),
        ("mute-a3", "Short guitar A3", SHORT, Some(57),
            "Samples/black/stac/staccato_a4_rr1.wav",
            "2fe737a3e3d9b8c37e6d0a60e343d1feaf586fe451bbf70f18052886c83c9372"),
    ]
    "FreePats · Spanish Classical Guitar",
    "freepats/spanish-classical-guitar/6f4eb1b092acc88f5448cea1a0001bd07b971af8/", [
        ("nylon-a2", "Nylon guitar A2", NYLON, Some(45),
            "samples/A2.flac",
            "692be630714f59824b612502034b53e9c376374386cb255b81a0bd3c4cdcdd92"),
        ("nylon-c3", "Nylon guitar C3", NYLON, Some(48),
            "samples/C3.flac",
            "eac0fe1fc03225d81f813667babee072662c101800bc5ad7fb12d9ef3324b986"),
        ("nylon-e3", "Nylon guitar E3", NYLON, Some(52),
            "samples/E3.flac",
            "f8cc3192a328f10cdb774ff3bf5efb06d1015e64c5ae141c1c31143bb329c915"),
        ("nylon-g3", "Nylon guitar G3", NYLON, Some(55),
            "samples/G3.flac",
            "d4f3277f48067a3b7e1818b34d08eeec66d727101c744554632397aeb7dd844d"),
        ("nylon-c4", "Nylon guitar C4", NYLON, Some(60),
            "samples/C4.flac",
            "e8fcd63c262ebef3e84d1f24242918cc578f8b0db54049ad109815b01d1226f0"),
        ("nylon-e4", "Nylon guitar E4", NYLON, Some(64),
            "samples/E4.flac",
            "b8882fbba2b6a9d0cbae02867be4273aa8f0fddd00bc6f3d993dff6c77997246"),
        ("nylon-a4", "Nylon guitar A4", NYLON, Some(69),
            "samples/A4.flac",
            "bac918520eb26172cd734e79df9c53fc206e5aab60884583dd7d9ab5b17d16d1"),
    ]
    "Karoryfer · Black and Blue Basses",
    "sfzinstruments/karoryfer.black-and-blue-basses/6e7d674cdb41be7a54dbccb15472401ad01099b9/", [
        ("bass-e1", "Electric bass E1", BASS, Some(28),
            "Samples/darkblack/reg/darkblack_e2_f_rr1.wav",
            "5546aeae5697f721422aae2a9badbd9a8ce2f2fb724003c4c2ff509a1c35e602"),
        ("bass-g1", "Electric bass G1", BASS, Some(31),
            "Samples/darkblack/reg/darkblack_g2_f_rr1.wav",
            "ba6d831c4a61edbec2c9dc1a1232a0cf0bf6f3e1ecc04c883fb8a6aa004afff2"),
        ("bass-a1", "Electric bass A1", BASS, Some(33),
            "Samples/darkblack/reg/darkblack_a2_f_rr1.wav",
            "a6383986468556b968be25d1267dda49183b3bd0c2200f7369d6357750db9fef"),
        ("bass-c2", "Electric bass C2", BASS, Some(36),
            "Samples/darkblack/reg/darkblack_c3_f_rr1.wav",
            "2475b600fae4653310a7c9da3313c333cb9733a5b508e3b8708d0bd78f839c22"),
        ("bass-d2", "Electric bass D2", BASS, Some(38),
            "Samples/darkblack/reg/darkblack_d3_f_rr1.wav",
            "bf00f6e6aec11c6cd2610ad4b549f0358b6e6db2a54a401c526739ff224412bf"),
        ("bass-e2", "Electric bass E2", BASS, Some(40),
            "Samples/darkblack/reg/darkblack_e3_f_rr1.wav",
            "9cf98829175d9a5c474210f8bc36f5f68f912263a333a77521a4bc1a40168d14"),
        ("bass-g2", "Electric bass G2", BASS, Some(43),
            "Samples/darkblack/reg/darkblack_g3_f_rr1.wav",
            "018376f19d3c68ad4530eebcc0f54dce79dfdd877532abe16fd84472d0c93462"),
        ("bass-a2", "Electric bass A2", BASS, Some(45),
            "Samples/darkblack/reg/darkblack_a3_f_rr1.wav",
            "a583dd7a5b02570d55f85280c34f664c3c24fdc8a405037c71dd3fc1df10283c"),
    ]
    "Versilian & Karoryfer · Virtuosity Drums",
    "sfzinstruments/virtuosity_drums/9f04cf9a734527edfbb0a4eee1f674e45bbf71bc/", [
        ("kick", "Close kick", "kit drums acoustic rock kick punch close", None,
            "Samples/kickmic/kick/kickmic_kick_snoff_vl4_rr1.flac",
            "27b2a5a46b0c361f5712c76f577076270edbb019c9c9df5b4de2d25e853ed52d"),
        ("kick-room", "Overhead kick", "kit drums acoustic kick air room resonance", None,
            "Samples/oh/kick/oh_kick_snon_vl4_rr1.flac",
            "48254fc11d8daab4601283205f0c0b7dcb6374f120aff4bda2191462ce2dde2d"),
        ("snare", "Snare center", "kit drums acoustic rock snare backbeat hard", None,
            "Samples/oh/snare/oh_snare_center_vl33.flac",
            "f14e363a33200fa9b0d80195dc49f873c1afaf40497da38dc88090412b23d5b4"),
        ("snare-soft", "Ghost snare", "kit drums acoustic snare soft ghost brushy", None,
            "Samples/oh/snare/oh_snare_center_vl13.flac",
            "2840bc3a0b9bbdb35145ba3bf41ded5913e8690385b40800b59012845de0df1e"),
        ("rimshot", "Snare rimshot", "kit drums acoustic snare rimshot crack", None,
            "Samples/oh/snare/oh_snare_rimshot_vl11.flac",
            "2b8593e3b171a479022a83e5a4a3645b88af970228f2805dab7e7664e4deb5b7"),
        ("rim", "Cross stick", "kit drums acoustic cross stick snare rim click", None,
            "Samples/oh/snare/oh_snare_crossstick_vl14.flac",
            "c2f3991d7664ad735f43c9d6b54bd363bc822f54bfe7ee9b3cab2b7de5935bce"),
        ("flam", "Snare flam", "kit drums acoustic snare flam fill", None,
            "Samples/oh/snare/oh_snare_flam_vl10.flac",
            "278a1ecef844553c5a718d58c243f1bc2a28b55251200ba87309f220cb437878"),
        ("hat", "Closed hi-hat", "kit drums acoustic hi-hat closed hats tight", None,
            "Samples/oh/hh/oh_hh_closed_vl3_rr1.flac",
            "328a4d33daf15c72362db234312eba56eda60c1668f5c39a5527d61279793fef"),
        ("hat-soft", "Soft hi-hat", "kit drums acoustic hi-hat closed hats soft", None,
            "Samples/oh/hh/oh_hh_closed_vl1_rr2.flac",
            "c8a05ec78f11f7ac4bdc00bbbdb6df445e45106f0adb4eb882ac42fdb0606234"),
        ("open-hat", "Open hi-hat", "kit drums acoustic hi-hat open hats cymbal", None,
            "Samples/oh/hh/oh_hh_open_vl3_rr1.flac",
            "046d72bfece4891ba114e090961cde55c7a42e9805a5a2a1b8f5f57e76a190fc"),
        ("ride", "Ride cymbal", "kit drums acoustic ride cymbal jazz", None,
            "Samples/oh/ride/oh_ride_ride_vl3_rr1.flac",
            "855f22d2408439f7944c056dab306003b8fc172310c92b37b63a6aef21aa4f5c"),
        ("crash", "Crash cymbal", "kit drums acoustic rock crash cymbal", None,
            "Samples/oh/crash/oh_crash_crash_vl3_rr1.flac",
            "28ac4dc5c130175555ef54009f9186e418a664c544c1f996058b5acd3b85ccb9"),
        ("rack-tom", "High tom", "kit drums acoustic rack tom high fill", None,
            "Samples/oh/htom/oh_htom_center_vl15.flac",
            "1d10ef0d8d32a82a67df3b6d9a174cb32c47a094c29935bc0db5edda7a828d22"),
        ("floor-tom", "Floor tom", "kit drums acoustic floor tom low fill", None,
            "Samples/oh/ltom/oh_ltom_center_vl15.flac",
            "f2bf707e734773f819f8b403c1ab1d73d99989ccfe4d3dfe726aea34d8f46c56"),
    ]
    "Versilian · VCSL",
    "sgossner/VCSL/c1ea7bcc3c7309650ab0da9d15c9cd1fbc4a4c7e/", [
        ("piano-c3", "Grand piano C3", PIANO, Some(48),
            "Chordophones/Zithers/Grand%20Piano%2C%20Steinway%20B/NoSus/JHPiano_NoSus_Close_C3_vl2_rr1.wav",
            "53c2cf94051119d240c8ccd4b9a91f07aa07333d845515c1ea1276daa775549e"),
        ("piano-e3", "Grand piano E3", PIANO, Some(52),
            "Chordophones/Zithers/Grand%20Piano%2C%20Steinway%20B/NoSus/JHPiano_NoSus_Close_E3_vl3_rr1.wav",
            "2b70fb0d25ecceb1310ec97d1b02e95662e5c3031cdf6e5a4ab8fbf505d30720"),
        ("piano-c4", "Grand piano C4", PIANO, Some(60),
            "Chordophones/Zithers/Grand%20Piano%2C%20Steinway%20B/NoSus/JHPiano_NoSus_Close_C4_vl3_rr1.wav",
            "238d6f0ed77d5696997e8be45e8d157389868cbd7396a59ad272c315fc464e5b"),
        ("piano-e4", "Grand piano E4", PIANO, Some(64),
            "Chordophones/Zithers/Grand%20Piano%2C%20Steinway%20B/NoSus/JHPiano_NoSus_Close_E4_vl3_rr1.wav",
            "b72f237661b97ed173208001cee95df9841529d980471c13a7eefb87ae8f6af2"),
        ("piano-c5", "Grand piano C5", PIANO, Some(72),
            "Chordophones/Zithers/Grand%20Piano%2C%20Steinway%20B/NoSus/JHPiano_NoSus_Close_C5_vl3_rr1.wav",
            "6635c5cfc5fcb95d476e7a6556d3e346b3ed32a85c814e953045e957c7d1217a"),
        ("clap", "Handclap", "percussion hand clap human acoustic", None,
            "Idiophones/Struck%20Idiophones/Claps/Clap_rr2.wav",
            "5ae64e838b76d0658cc541f07c3c7dcfd4b08815a915f32843a8279bf2c33b9a"),
        ("shaker", "Hand shaker", "percussion shaker high rattle", None,
            "Idiophones/Struck%20Idiophones/Shaker%20-%20Legacy/shake2.wav",
            "cf6d10905a343c3c5229e0f82a8a3312af7636bb271b792d5ae272b248719af4"),
        ("tambourine", "Tambourine hit", "percussion tambourine jingle hit", None,
            "Idiophones/Struck%20Idiophones/Tambourine%201/Tamb1_Hit_v2_rr1_Mid.wav",
            "885ebf1d70f8e888f576682e4e4112b92b69649162f392c83b3379c91a09cf41"),
        ("marimba-f4", "Marimba F4", "mallets marimba acoustic wood", Some(65),
            "Idiophones/Struck%20Idiophones/Marimba/Marimba_hit_Outrigger_F3_med_01.wav",
            "a493b31ac2e588ed961c522a66b790acc584b59a08918bd7193d6e6fa8df4756"),
        ("marimba-c5", "Marimba C5", "mallets marimba acoustic wood", Some(72),
            "Idiophones/Struck%20Idiophones/Marimba/Marimba_hit_Outrigger_C4_med_01.wav",
            "3e88c006eef05e8f7891f8f6027042006199a4ec3b53a0ad7308f9782a52d4df"),
        ("bell-c6", "Glockenspiel C6", "mallets glockenspiel bright bell chime", Some(84),
            "Idiophones/Struck%20Idiophones/Glockenspiel/glock_medium_C5_01.wav",
            "635f898e0bcb6975b96b18efd9c896f6f1b97ff12174a339ada4814e49675660"),
        ("bell-g6", "Glockenspiel G6", "mallets glockenspiel bright bell chime", Some(91),
            "Idiophones/Struck%20Idiophones/Glockenspiel/glock_medium_G5_01.wav",
            "7045c0ef7260e2f1ad11a64406cf7575ed898d1207a91104d33d78caefac63e4"),
    ]
    "Michael Fischer · TR-808",
    "tidalcycles/sounds-tr808-fischer/85fbecf1bec32553395625ea659e2a56dfd7c0e1/", [
        ("kick-808", "808 kick", "drums electronic kick 808 punch hip-hop trap", None,
            "bd8/BD5075.WAV",
            "9ed0c14f09d091b78aa962bb0184813c02e6657857c86ff33c14b2f9daab6558"),
        ("sub-808", "808 sub G1", "drums sub bass 808 low hip-hop trap decay", Some(31),
            "bd8/BD0075.WAV",
            "75ab3c2b179c47c718a740dbae97f792442b739ca28df9e2ab59aea6c26b0496"),
        ("snare-808", "808 snare", "drums electronic snare 808 hip-hop trap", None,
            "sd8/SD5075.WAV",
            "90573488de690a12adecf18c9967950c4bb0da11aa9b14becffeeea723dab251"),
        ("clap-808", "808 clap", "drums electronic clap 808 hip-hop trap", None,
            "cp8/CP.WAV",
            "376429bb81cb48d1f392a11cd066c32ffb7883d445b2488704ea52e46bb08286"),
        ("hat-808", "808 closed hat", "drums electronic 808 hats closed hi-hat trap", None,
            "ch8/CH.WAV",
            "c9f30ff2b4d73b03f41960e504e03c54e9a59697af666fe4d155bab9cd1ccae6"),
        ("open-808", "808 open hat", "drums electronic 808 hats open hi-hat trap", None,
            "oh8/OH50.WAV",
            "84ae3220fab2396380fb6ba6032bcec7c55a6d3f621d30a13c11fdeaa099aff7"),
        ("cowbell", "808 cowbell", "percussion electronic 808 cowbell phonk", None,
            "cb8/CB.WAV",
            "1468cbd6c75a1f23b50a15968796c256c74893a35aa3824c6663db82c271f28d"),
        ("rim-808", "808 rim", "drums electronic rim click 808 hip-hop", None,
            "rs8/RS.WAV",
            "20d5cd385c0f8c3a24bbfe78c2e2747776841ede6185bc0fe93f97f0b455b89c"),
    ]
}

// Static backing storage lets search results borrow the index without allocating
// thousands of strings or contacting a third party on every query.
use std::sync::LazyLock;
static INDEX: LazyLock<String> = LazyLock::new(|| {
    use std::io::Read;
    let mut text = String::new();
    flate2::read::GzDecoder::new(&include_bytes!("sample_catalog/vcsl.tsv.gz")[..])
        .read_to_string(&mut text)
        .expect("bundled VCSL index");
    text
});
pub(crate) static RECORDINGS: LazyLock<Vec<Recording>> = LazyLock::new(|| {
    STARTERS
        .iter()
        .copied()
        .chain(INDEX.lines().map(|line| {
            let mut fields = line.split('\t');
            Recording {
                id: fields.next().unwrap(),
                name: fields.next().unwrap(),
                tags: fields.next().unwrap(),
                root: fields.next().unwrap().parse().ok(),
                url: fields.next().unwrap(),
                source: "Versilian · VCSL",
                digest: fields.next().unwrap(),
            }
        }))
        .collect()
});

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn recording_ids_and_pins_are_unique() {
        let mut ids = HashSet::new();
        let mut hashes = HashSet::new();
        let hex = |s: &str, len| s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit());
        for recording in RECORDINGS.iter() {
            let id = recording.id;
            assert!(!id.is_empty() && ids.insert(id), "{id}");
            assert!(
                id.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            );
            assert!(
                !recording.name.is_empty()
                    && !recording.tags.is_empty()
                    && !recording.source.is_empty()
            );
            assert!(recording.root.is_none_or(|pitch| pitch <= 127));
            assert!(
                hex(
                    recording.digest,
                    if id.starts_with("vcsl-") { 40 } else { 64 }
                ) && hashes.insert(recording.digest),
                "{id}"
            );
            let path = recording
                .url
                .strip_prefix("https://raw.githubusercontent.com/")
                .unwrap();
            assert!(
                path.split('/')
                    .nth(2)
                    .is_some_and(|revision| hex(revision, 40)),
                "{id}"
            );
            assert!(!path.contains(['?', '#', ' ']));
            assert!(matches!(
                path.rsplit('.').next(),
                Some("wav" | "WAV" | "flac")
            ));
        }
    }
}
