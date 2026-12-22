//! The published dumps of the MTX firmware, by chip, size and SHA-1.
//!
//! The names and checksums are those of MAME's ROM set `mtx512`.
//! `emu198x-shell` finds a chip by them whatever its file is called, on its own
//! or in a set's zip.

use emu198x_shell::{DumpPart, KnownFirmware};

use crate::profiles::{Model, ROM_FIRMWARE_ID};

const ASSEM: DumpPart = DumpPart::whole(
    "mtx1c.10h",
    0x2000,
    "d1882c4ea61a68b1715bd634ded5603e18a99c5f",
);

/// Three 8 KiB chips: OS, BASIC and the assembler. The UK set, then the German.
const KNOWN: &[KnownFirmware] = &[
    KnownFirmware::new(
        ROM_FIRMWARE_ID,
        &[
            DumpPart::whole(
                "mtx1a.9h",
                0x2000,
                "3804503a58f0bcdea96bb6488833782ebd03976d",
            ),
            DumpPart::whole(
                "mtx1b.8h",
                0x2000,
                "c49782a82a7f068c1195cd967882ba9edd546eaf",
            ),
            ASSEM,
        ],
    ),
    KnownFirmware::new(
        ROM_FIRMWARE_ID,
        &[
            DumpPart::whole(
                "mtx2a.9h",
                0x2000,
                "8c950051b830e5e0c41072d6bd893151acd3839d",
            ),
            DumpPart::whole(
                "mtx2b.8h",
                0x2000,
                "3ec1f7f476a21ca3206012ded22198c020b47f7d",
            ),
            ASSEM,
        ],
    ),
];

pub(crate) const fn known_firmware(model: Model) -> &'static [KnownFirmware] {
    match model {
        Model::Mtx500 | Model::Mtx512 => KNOWN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dump_is_for_an_image_its_model_takes() {
        for model in Model::ALL {
            let sources = model.firmware_sources();
            for entry in known_firmware(model) {
                assert!(
                    sources.iter().any(|source| source.id == entry.id),
                    "{model:?}: {}",
                    entry.id
                );
                assert_eq!(entry.image_size(), 0x6000, "{model:?}: {}", entry.id);
                for part in entry.parts {
                    assert!(part.offset + part.length <= part.size, "{}", part.chip);
                    assert_eq!(part.sha1.len(), 40, "{}", part.chip);
                }
            }
        }
    }
}
