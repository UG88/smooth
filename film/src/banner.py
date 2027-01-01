"""Render the silent README loop from Smooth's demo layers, independently of the film."""
import argparse
import json
import math
from pathlib import Path

from PIL import Image
from stage import FLAT, S, T, Stage, font, lerp, ramp, smooth

# Stage uses a 1920 x 1080 canvas. The banner is the middle 540 units.
FPS, SECONDS = 30, 11
TILES = [(0.520, 0.545, 1.0), (0.905, 0.885, 1.0), (0.925, 0.862, 1.0), (0.665, 0.490, 1.0)]
WHITE = (0.975, 0.972, 1.0)
DOCK = ('bar/cpu', 'bar/status', 'bar/apps', 'bar/ai')
MUSIC, CLOCK, TIMER, ALARM, IDLE, NEXT = 1.45, 3.75, 5.65, 8.65, 9.85, 10.45


def ease(x):
    return smooth(smooth(x))


def centered(x, y, w, h):
    return x - w / 2, y - h / 2, w, h


class Banner:
    def __init__(self, layers):
        self.layers = layers
        self.views = json.loads((layers / 'layers.json').read_text(encoding='utf8'))
        self.theme = self.views['palette']
        self.stage = Stage(1920, 1080)
        self.names = [(0, 'pill-music'), (MUSIC, 'island-music'), (CLOCK, 'island-clock'),
                      (TIMER, 'pill-timer:3'), (TIMER + 1, 'pill-timer:2'),
                      (TIMER + 2, 'pill-timer:1'), (ALARM, 'pill-alarm'),
                      (IDLE, 'dynamic-island'), (NEXT, 'pill-music')]

    def content(self, name, pos, opacity, t, clip=(0, 0, 0, 0), radius=0):
        if opacity <= 0.001:
            return
        s = self.stage
        x, y, w, h = pos
        data = self.views[name]
        width, height = data['at'][2:]
        matrix = FLAT @ T(x, y) @ S(w / width, h / height)
        s.pic(FLAT, str(self.layers / data['file']), pos, opacity, clip=clip, clipr=radius)
        for sprite in data['sprites']:
            s.pic(matrix, str(self.layers / sprite['file']), sprite['at'], opacity)
        # The compositor draws these five bars separately from the player.
        if data['wave']:
            x0, y0, ww, hh = data['wave']['at']
            col = (*data['wave']['colour'][:3], opacity)
            a = math.tau * t / SECONDS
            for i in range(5):
                level = 0.53 + 0.25 * math.sin((15 + i * 2) * a + i) + 0.18 * math.sin(29 * a + 1.4 * i)
                bar = centered(x0 + (i + 0.5) * ww / 5, y0 + hh / 2, ww * 0.125, 3 + level * (hh - 3))
                s.line(matrix, bar, 1.5, 0, col, col)

    def brand(self, opened):
        s = self.stage
        x, y = lerp(960, 546, opened), lerp(530, 497, opened)
        size, mark, gap = 118, 132, 10
        width = font(size).getlength('Smooth')
        left = x - (mark + 34 + width) / 2
        s.shade(FLAT, x, y, 720, 245, 0.54)
        side = (mark - gap) / 2
        for i, col in enumerate(TILES):
            box = (left + (i % 2) * (side + gap), y - mark / 2 + (i // 2) * (side + gap), side, side)
            s.glass(FLAT, [box], [side * 0.38],
                    dict(top=(0, 0, 0, 0), bottom=(0, 0, 0, 0), rim=(1, 1, 1, 0.42)),
                    lens=0, bez=12, shade=0.75, fill=(*col, 1.0))
        s.say(FLAT, 'Smooth', left + mark + 34, y + 41, size, WHITE, shadow=0.3)
        s.say(FLAT, 'Dynamic Island', x, y + 149 - 15 * opened, 48, WHITE,
              anchor='m', alpha=opened ** 2, weight=500, shadow=0.4)

    def dock(self, t, opened):
        if opened > 0.99:
            return
        s = self.stage
        z, gap = 1.62, 9
        widths = [self.views[name]['at'][2] for name in DOCK]
        left = 960 - (sum(widths) + gap * (len(widths) - 1)) * z / 2
        boxes = []
        for width in widths:
            boxes.append((left, 681 + 210 * opened, width * z, 40 * z))
            left += (width + gap) * z
        s.glass(FLAT, boxes, [20 * z] * len(boxes), self.theme, clear=0.14,
                shade=0.85, lens=15, sweep=2800 * (t % 3.65) / 1.95)
        for name, box in zip(DOCK, boxes):
            self.content(name, box, 1, t)

    def island(self, t, opened, split, theme):
        s = self.stage
        index = max(i for i, (start, _) in enumerate(self.names) if t >= start)
        start, name = self.names[index]
        old = self.names[index - 1][1]
        age = t - start
        expands = start in (MUSIC, TIMER)
        change = ramp(age, 0, 0.58 if expands else 0.32, ease)
        cx, cy = lerp(960, 1345, split), lerp(364, 540, opened)

        def size(key):
            scale = 1.15 if key.startswith('island') else 1.75
            return tuple(v * scale for v in self.views[key]['at'][2:])

        # Animate the glass itself. The labels stay sharp and never stretch.
        w, h = (lerp(a, b, change) for a, b in zip(size(old), size(name)))
        box = centered(cx, cy, w, h)
        radius = lerp(min(size(old)[1] / 2, 38), min(size(name)[1] / 2, 38), change)
        glass = lerp(float(old != 'dynamic-island'), float(name != 'dynamic-island'), change)
        if glass > 0.001:
            s.glass(FLAT, [box], [radius], self.theme, lens=12, alpha=glass,
                    shade=0.95 * opened, bez=10)
        if start == CLOCK:
            # Let the colour wipe reveal Clock without superimposing two sets of controls.
            key = old if theme == 'violet' else name
            width, height = size(key)
            self.content(key, (cx - width / 2, box[1], width, height), 1, t, box, radius)
        elif old == name or (name.startswith('pill-timer') and old.startswith('pill-timer')):
            self.content(name, box, 1, t)
        else:
            # Uncover the expanded panel from its top edge, as the native shell does.
            for key, progress in [(old, 1 - change), (name, change)]:
                width, height = size(key)
                if key.startswith('island'):
                    opacity = ramp(progress, 0.17, 0.72)
                    scale = min(1, w / width)
                    pos = (box[0], box[1], width * scale, height * scale)
                else:
                    opacity = ramp(progress, 0.69, 0.98)
                    if key in ('pill-music', 'pill-alarm') and width > w:
                        opacity *= ramp(w / width, 0.82, 0.98)
                    pos = centered(cx, cy, width, height)
                self.content(key, pos, opacity, t, box, radius)

    def scene(self, target, t, theme):
        s = self.stage
        opened = ramp(t, MUSIC, MUSIC + 0.58, ease) - ramp(t, TIMER, TIMER + 0.58, ease)
        # Move sideways before growing to keep the wordmark clear of the panel.
        split = ramp(t, MUSIC - 0.28, MUSIC + 0.18) - ramp(t, TIMER + 0.40, TIMER + 0.86)
        phase = math.tau * t / SECONDS
        s.begin(target)
        offset, seed = {'violet': (560, 3.4), 'coral': (390, 9.4), 'mint': (420, 14.0)}[theme]
        # Keep the wallpaper moving across the loop boundary.
        s.wall(FLAT, (0, 0, 1920, 1080), theme, seed + 0.95 * math.sin(phase),
               dim=0.81, org=(-126 + 42 * math.cos(phase), offset - 450, 1130, 0))
        s.light(FLAT, 960, 578, 445, tuple(self.theme['accent'][:3]), 0.14, 1.9)
        s.frost(24)
        self.brand(split)
        self.dock(t, split)
        self.island(t, opened, split, theme)

    def frame(self, t):
        s = self.stage
        cues = [(0, 'violet'), (CLOCK, 'coral'), (TIMER, 'mint'), (IDLE, 'violet')]
        i = max(i for i, (a, _) in enumerate(cues) if t >= a)
        a, theme = cues[i]
        self.scene(s.A, t, theme)
        if i and t < a + 0.84:
            self.scene(s.B, t, cues[i - 1][1])
            u = (t - a) / 0.84
            s.wipe(s.B, s.A, s.C, 1345 if i != 3 else 960, 540 if i != 3 else 364,
                   1700 * (1 - (1 - u) ** 2), 0.35 * (1 - u), WHITE, 0.26 * (1 - u))
            return s.C
        return s.A

    def render(self, n):
        self.stage.expose(self.frame(n / FPS), 1, True)
        pixels = self.stage.develop(0, bloom=0.32, vig=0.22, grain=0.004, nv12=False)
        return Image.fromarray(pixels[270:810]).resize((1280, 360), Image.Resampling.LANCZOS)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('output', type=Path)
    parser.add_argument('--layers', type=Path, default=Path('film/layers/banner'))
    parser.add_argument('--preview', action='store_true')
    args = parser.parse_args()
    scene = Banner(args.layers)
    if args.preview:
        for n in [0, 43, 52, 82, 117, 136, 180, 190, 274, 308, 329]:
            scene.render(n).save(args.output.with_name(f'frame-{n}.png'))
        return
    frames = [scene.render(n) for n in range(FPS * SECONDS)]
    times = [round(1000 * n / FPS) for n in range(len(frames) + 1)]
    frames[0].save(args.output, save_all=True, append_images=frames[1:], loop=0,
                   duration=[b - a for a, b in zip(times, times[1:])], quality=86, method=4)


if __name__ == '__main__':
    main()
