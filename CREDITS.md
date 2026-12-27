# Credits

TwilightLauncher's seasonal weather layer reuses animation work published by
other people. The original effects are credited here and above each port in
`src/index.css` and `src/components/Weather.tsx`.

## Spring petals — jquery-sakura (look only)

- **Author:** Timo Schäfer (© 2014)
- **Source:** <https://github.com/sonht1109/sakura-petal-falling-css>
- **Licence:** MIT. The copyright notice is reproduced above the petal rules in
  `src/index.css`, as the licence requires.
- **What is reused:** the petal's *appearance* — the soft pink palette and the
  lopsided rounded silhouette, both adjusted for this launcher (an added
  highlight, a sharper tip, a new corner radius).
- **What is not reused:** the plugin's falling mechanic. Its fall/blow/sway
  keyframes, its nine sway angle sets, its six wind directions and its DOM
  spawning are all gone. The launcher's petals fall on a track sized to the
  weather layer, fade at both ends, flutter with the `translate` property and
  tumble on a per-petal 3D axis.

## Summer rain — "CSS Rain Effect"

- **Author:** Aaron Rickard (`arickle`)
- **Source:** <https://codepen.io/arickle/pen/XKjMZY>
- **Licence:** none stated by the author. CodePen pens are publicly viewable
  but not automatically licensed for reuse, so this port is used with
  attribution and should be replaced with an original implementation if the
  author asks for it to be removed.
- **Used for:** the drop/stem/splat structure, the 2–5% lateral walk, the
  0.5xx-second loop and the 75 % landing point. The pen's demo toggles
  (splat, back row, single drop) are not ported.

## Autumn leaves — "CSS falling leaves"

- **Author:** uurrnn
- **Source:** <https://codepen.io/uurrnn/pen/WNLVdN>
- **Licence:** none stated by the author. Same caveat as the rain effect:
  attributed reuse, replaceable on request.
- **Used for:** the three `falling` keyframe variants, the leaf sizes,
  gradients, opacities and the fifteen staggered delays.

## Seasonal scenery and housekeeping

The landscapes, cottage, seasonal trees, ground textures and cleaning robot are original artwork for Twilight Launcher.

## Winter snow

Original work for this project, generated per day from a seeded RNG.

## World map

[conic-worldmap](https://github.com/conic-apps/conic-worldmap) renders Java terrain in the desktop launcher.

MIT License

Copyright (c) 2026-present Broken-Deer

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## Minecraft profile banners

The offline WebP thumbnails in `public/profile-banners` use the [Polyfrost OneClient version artwork catalog](https://data-v2.polyfrost.org/oneclient/versions/arts.json). Minecraft artwork belongs to its respective owners and is separate from the launcher code license.
