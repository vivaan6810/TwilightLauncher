# Credits

TwilightLauncher's seasonal weather layer reuses animation work published by
other people. The original effects are credited here and above each port in
`src/index.css` and `src/components/Weather.tsx`.

## Spring petals — jquery-sakura

- **Author:** Timo Schäfer (© 2014)
- **Source:** <https://github.com/sonht1109/sakura-petal-falling-css>
- **Licence:** MIT. The copyright notice is reproduced in `src/index.css` and
  `src/components/Weather.tsx`, as the licence requires.
- **Used for:** petal geometry, the fall/blow/sway timing constants and the
  nine sway angle sets. The plugin's DOM spawning is not used; the launcher
  renders a fixed pool of petals instead.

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

## Winter snow

Original work for this project, generated per day from a seeded RNG.
