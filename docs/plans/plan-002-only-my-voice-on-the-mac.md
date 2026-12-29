# Plan 002: Only my voice, decided on the Mac

State: built 2026-12-29; approved by the user ("the text enters the field once the phrase was judged"). Not yet tried with the real microphone.

## What was wrong
- untype never checked a voice. It sent 4 s of sample before each stream and kept the label the provider (Soniox) gave it. The provider gives
  the user another label than the sample's, or their label to someone else: dialogues that went through it (below) lost everything or nothing.
- The sample of 2026-12-28 23:31 was quiet night speech (-47 dB; by day -17 to -25 dB; the macOS input volume was 50 %).
- Chunks of the microphone were one task each and could change places after a stall (302 of 2,000 in a stand-in). Now one queue
  (`deliver_in_order`).

## How it was measured
`test_scripts/voice-lab`: 24 streams (12 dialogues, two samples each; 1 to 4 minutes) of the user's speech, from two recordings, in turn with Greek readers of FLEURS whose sound was
given the colour of the user's microphone and room. They went through the live provider; `voice_replay_tests.rs` replays its tokens through the
code of the app. Taught with 35 s of another day. No colleague's voice left the Mac, and none is in the repository.

| words, second recording | user's lost | others let in |
|---|---|---|
| the filter until now, sample of 28/12 (quiet) | 68.9 % | 0.0 % |
| the filter until now, a good sample of another day | 2.2 % | 0.2 % |
| judged on the Mac | 1.4 % | 0.1 % |

The filter until now is all or nothing: with the same good sample it lost 64 % in the first recording.

- For the judge the first recording cannot be scored (37 % "lost", 1 % let in): about a fifth of what the provider labelled as the user there is another voice (its pieces are like each
  other, 0.84, and unlike the user, 0.47). Of the pieces that are like the user none was dropped.
- Real colleagues, from calls, coloured the same way: at most 0.9 % of pieces of 1 to 3 s taken for the user. The user's own: none lost from 2 s on,
  about 9 % of single words of 1 s when judged alone; in a stream their neighbours help.
- Quiet night speech is not recognised by a voice taught by day. It must be taught too.

## What was learned on the way
- The provider gives each piece of text a moment of 60 ms, not its length. Phrases cut at "pauses" of 300 ms were crumbs, and nearly all
  errors were there; 900 ms is right.
- Comparing with strangers is what makes it work; a second model adds nothing.
- A label is a weak witness: it weighs half of what was heard under it lately, never more than 4 s.
- First numbers in this file (6.7 % / 3.3 %) knew the ends of the turns beforehand and compared microphone with call sound: withdrawn.
- Learning by itself from old recordings or from dictations: tried on recordings, it let more strangers in. Not built.

## Not covered
Two people speaking at once: no usable open model (all found are for research or non-commercial use). The microphone's side of a meeting still uses
the provider's labels.
