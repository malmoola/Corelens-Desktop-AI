// Where the main thread goes while one device is dragged on the campus
// fixture, or with GRID=n (or ROW=G1|G2) on the bench's grid at the zoom of
// the bench row being explained: frame pacing, the functions it spent
// longest in, the DOM elements per device and per link, and with TRACE=1
// the engine's stages per frame and the ten longest frames, with COUNT=1
// the calls made per frame. The options are profileMain's, in bench-lib.mjs.
//
//     CV_URL=http://localhost:4174/ ROW=G1 TRACE=1 node e2e/profile-drag.mjs
//     CV_URL=http://localhost:4175/ ROW=G2 COUNT=1 node e2e/profile-drag.mjs   # an unminified build
/* eslint-env node */
import { profileMain } from "./bench-lib.mjs";

await profileMain({ kind: "drag" });
