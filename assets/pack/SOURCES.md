# Sources

Where every file in this pack came from. `catalog/files.csv` has the SHA-256 of every file
as it sits here. The original downloads are kept in `~/source/pd_instrument_samples` and
`~/source/pd_spoken_samples`.

## Spoken recordings (`spoken/`)

These are 60 of the 70 recordings cleared in `~/source/pd_spoken_samples/pd_sources.csv`, copied
unchanged. For each one, `catalog/spoken.csv` gives the download URL, the page describing it,
the access time, the SHA-256 of the file as downloaded, and the legal basis for public-domain
status:

- **U.S. government works** (NASA mission audio; the National Archives copy of FDR's speech)
  have no copyright under 17 U.S.C. § 105.
- **Recordings published before 1923** have been U.S. public domain since 1 Jan 2022.
  **Will Rogers (1923)** has been since 1 Jan 2024, or 2025 if the disc was issued in 1924. Both
  rules come from the Music Modernization Act, 17 U.S.C. § 1401(a)(2).

All were converted with ffmpeg to 44.1 kHz 16-bit (FLAC for recordings over 20 minutes, WAV
otherwise). Recordings with weaker documentation were left out of this pack: films, TV, the
NASA JFK clips, Houdini (unpublished) and the NASA science sonifications.
`~/source/pd_spoken_samples/SOURCES.md` covers those too.

The 10 cleared recordings over 15 minutes were left out of this browser version to save space.
They're the Apollo 11 Day 1 and Day 5 highlight reels, Eisenhower's farewell address, and the
Supreme Court arguments in Miranda, the Pentagon Papers case and U.S. v. Nixon. All are in
`~/source/pd_spoken_samples`.

## Piano (`instruments/grand_piano_steinway_b/`)

From the Versilian Community Sample Library (VCSL), by Versilian Studios, CC0 1.0
(`LICENSE` in the folder). Repo <https://github.com/sgossner/VCSL>, commit
`c1ea7bcc3c7309650ab0da9d15c9cd1fbc4a4c7e`, download SHA-256
`e4f9ed1fd698306627bc4911c7b7c8db2506cf3d00d486b630723855cc4ed529`. Every file was matched
against GitHub's git hash for that commit. The note map comes from the SFZ file in the same
repo's `v1.2.2-RC` tag.

The 225 samples here are the ones the map plays with the sustain pedal up (126 notes and 99
release noises). They were converted from 44.1 kHz 24-bit WAV to Ogg Opus at 128 kbps. Notes
longer than 10 s were cut at 10 s, with a fade from 8.5 s. File names are the originals,
lower-cased, with `#` written as `s`. The untouched WAVs are in
`~/source/pd_instrument_samples/vcsl/Chordophones/Zithers/Grand Piano, Steinway B/`.

## Kicks (`edm/meadowlark_kicks/`)

From the Meadowlark DAW factory library, CC0 1.0. Repo
<https://github.com/BillyDM/meadowlark-factory-library>, commit
`9e99c929508cd6c59bffd8cd953525b712bf9af1`, download SHA-256
`c2d990ef2560b19dcffb91309c36c04096980737d75b953386fd5e3a974eebdc`. Copied unchanged.

## Not in this folder

Eight more CC0 libraries (305 instruments) are downloaded and verified in
`~/source/pd_instrument_samples`, which has its own `SOURCES.md`: the rest of VCSL, VSCO 2
CE, and Karoryfer's guitars, basses, synths and drum kit. They were left out of this browser
version to keep it small.

## Generated EDM kit (`edm/generated/`)

Synthesized from scratch on 2026-12-11 by `gen_edm.py`, which is included in the folder. No recordings or samples were used. The generator is seeded, and re-running it produced byte-identical files. It covers 161 WAVs: 44.1 kHz, 16-bit stereo, peaks at -1 dBFS, and every pitched note within 10 cents of its name. They're dedicated to the public domain under CC0 1.0 by the owner of this pack (`edm/generated/LICENSE`). Names like "808" and "909" describe the synthesis style only; no Roland audio is involved.

## Build

Assembled 2026-12-11 by `~/source/pd_instrument_samples/tools/build_bundle.py --web vcsl.grand_piano_steinway_b --spoken-max-min 15`.
The spoken and EDM files are reflinked copies of the originals: they share disk blocks but are
independent files.
