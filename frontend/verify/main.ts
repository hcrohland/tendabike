import { mount } from "svelte";
// Scratch.svelte is the browser entry (docs/component-verify.md): overwrite
// it to mount the component under test, run the check, then restore it. It
// defaults to the Example.svelte gallery, which the jsdom gate
// (verify-harness.test.ts) imports directly — so the gate is insulated from
// scratch edits.
import Scratch from "./Scratch.svelte";
// The app's real theme (via theme.css, which also points Tailwind's
// candidate scan at src/): the harness verifies against the same tokens the
// app renders with, so the two can never drift.
import "./theme.css";

mount(Scratch, { target: document.getElementById("app")! });
