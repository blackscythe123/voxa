# Spike: Voxa as a macOS input method

Question: can Voxa put text into the app in front without the permission macOS describes as control
of the whole Mac? Tried on macOS 27.3.1, 24 December 2026. Not part of the app, not built by CI.

**Yes.** A *palette* input method (the kind Apple's own dictation uses) runs next to the user's
keyboard, which stays as it is. Text went into a native text view and a web page's text area, with
Hindi and an emoji, four times out of four once focus was checked. No Accessibility or System & App
Protection Override, and the clipboard was not touched.

What the user has to do: turn it on once in Keyboard settings. `TISEnableInputSource` opened
that page and returned before the input method was on.

Still open:

- VS Code, Chrome, Word, Slack and terminals, and password fields (macOS is expected to block those).
- The first activation in an app: the first version once inserted into the wrong app after a focus
  change, so the target app is now checked before every insert.
- Voxa to input method: the spike uses a message port any app could send to. A real one needs XPC and
  a check of the caller's code signature.
- Installing and updating a second bundle in `~/Library/Input Methods`, signed and notarized.

On this branch a dictation in the Mac app goes through the input method when it is on, and is copied
when it is not or when the cursor is in another app. It never presses Cmd+V, so "Paste for me" does
nothing here.

`./build.sh <folder>` builds and installs nothing. To try it, copy `VoxaSpike.app` to
`~/Library/Input Methods`, then `source register`, `source enable`, turn it on in Settings,
`source select`, and `source insert "text" <bundle id>`. To remove it: `source deselect`,
`source disable`, and delete the app.
