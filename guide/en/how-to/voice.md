# Record a voice

A response is spoken from a `.fuz` file: the sound and the movement of the lips together. OpenCK makes it with xWMAEncode and LipGenerator, which
come with the [Creation Kit](../reference/limits.md#other-programs).

!!! warning

    Files recorded in OpenCK have not been tested in the game yet. Listen to a few of them there before you record everything.

## One response

1. Choose **Character → Filtered Dialogue…**, then a quest, a topic and an info.
2. Press **Voice**. The list shows every voice type that can say the line and whether its file is there.
3. Press ⏺ beside a voice type.
4. Choose the microphone and press **Record**. Read the line and press **Stop**. A recording stops by itself after five minutes.
5. Listen with **Play**. If it is no good, record again.
6. Press **Save**.

To use a recording made elsewhere, press **Import WAV…** instead of recording.

The file goes to `Data\Sound\Voice\<plugin>\<voice type>`. The previous one is kept in `OpenCK_backup\Voice` in the game folder. Without
LipGenerator the voice is saved, but the lips do not move.

If only silence is recorded, check that Windows lets desktop programs use the microphone: **Settings → Privacy & security → Microphone**.

## Many files at once

1. Put the `.wav` files into the voice folders, named as the game wants them: the name is that of the `.fuz`.
2. Choose **Gameplay → Facial Animation…**.
3. Tick **Pack the sound and the lips into FUZ** and start.

A `.lip` file that lies beside a `.wav` is used as it is.
