import { Canvas, Path2D, Text, View, token } from "nsh";

export type IconTone = "foreground" | "secondary" | "muted" | "primary" | "success" | "destructive" | "on-blackout";
export type RingTone = "primary" | "muted" | "destructive" | "on-blackout" | "foreground" | "secondary";
export type RingTrackTone = "divider" | "muted" | "border" | "island-border" | "secondary";

const circle = (cx: number, cy: number, r: number) =>
  `M${cx - r} ${cy} A${r} ${r} 0 1 0 ${cx + r} ${cy} A${r} ${r} 0 1 0 ${cx - r} ${cy}`;

export const ICON_PATHS = {
  search: [circle(11, 11, 7), "M20 20 L16 16"],
  clipboard: [
    "M9 3 H15 A1 1 0 0 1 16 4 V6 A1 1 0 0 1 15 7 H9 A1 1 0 0 1 8 6 V4 A1 1 0 0 1 9 3 Z",
    "M16 5 H18 A2 2 0 0 1 20 7 V19 A2 2 0 0 1 18 21 H6 A2 2 0 0 1 4 19 V7 A2 2 0 0 1 6 5 H8",
  ],
  volume: [
    "M11 5 L6 9 H3 V15 H6 L11 19 Z",
    "M15.5 8.5 A5 5 0 0 1 15.5 15.5",
    "M18.5 6 A9 9 0 0 1 18.5 18",
  ],
  "volume-mute": [
    "M11 5 L6 9 H3 V15 H6 L11 19 Z",
    "M22 9 L16 15",
    "M16 9 L22 15",
  ],
  "volume-boost": [
    "M10 5 L5 9 H2 V15 H5 L10 19 Z",
    "M13.5 9 A4.5 4.5 0 0 1 13.5 15",
    "M19 9 V15",
    "M16 12 H22",
  ],
  folder: [
    "M3 7 A2 2 0 0 1 5 5 H9.5 L11.5 7.5 H19 A2 2 0 0 1 21 9.5 V18 A2 2 0 0 1 19 20 H5 A2 2 0 0 1 3 18 Z",
  ],
  file: [
    "M14 3 H6 A2 2 0 0 0 4 5 V19 A2 2 0 0 0 6 21 H18 A2 2 0 0 0 20 19 V9 Z",
    "M14 3 V9 H20",
  ],
  terminal: ["M4 17 L10 11 L4 5", "M12 19 H20"],
  server: [
    "M4 4 H20 A2 2 0 0 1 22 6 V9 A2 2 0 0 1 20 11 H4 A2 2 0 0 1 2 9 V6 A2 2 0 0 1 4 4 Z",
    "M4 13 H20 A2 2 0 0 1 22 15 V18 A2 2 0 0 1 20 20 H4 A2 2 0 0 1 2 18 V15 A2 2 0 0 1 4 13 Z",
    "M6 7.5 H6.05",
    "M6 16.5 H6.05",
  ],
  calculator: [
    "M5 3 H19 A2 2 0 0 1 21 5 V19 A2 2 0 0 1 19 21 H5 A2 2 0 0 1 3 19 V5 A2 2 0 0 1 5 3 Z",
    "M7 7 H17",
    "M8 12 H8.05",
    "M12 12 H12.05",
    "M16 12 H16.05",
    "M8 16 H8.05",
    "M12 16 H12.05",
    "M16 16 H16.05",
  ],
  coffee: [
    "M17 8 H19 A3 3 0 0 1 19 14 H17",
    "M3 8 H17 V15 A4 4 0 0 1 13 19 H7 A4 4 0 0 1 3 15 Z",
    "M6 3 V5",
    "M10 3 V5",
    "M14 3 V5",
  ],
  sun: [
    circle(12, 12, 4),
    "M12 2.5 V4.5",
    "M12 19.5 V21.5",
    "M2.5 12 H4.5",
    "M19.5 12 H21.5",
    "M5.3 5.3 L6.7 6.7",
    "M17.3 17.3 L18.7 18.7",
    "M18.7 5.3 L17.3 6.7",
    "M6.7 17.3 L5.3 18.7",
  ],
  moon: ["M20 14.5 A8 8 0 1 1 9.5 4 A7.5 7.5 0 0 0 20 14.5 Z"],
  sparkles: [
    "M12 3 L13.8 8.8 L19.5 10.5 L13.8 12.2 L12 18 L10.2 12.2 L4.5 10.5 L10.2 8.8 Z",
    "M19 15 V19",
    "M17 17 H21",
  ],
  keyboard: [
    "M4 6 H20 A2 2 0 0 1 22 8 V16 A2 2 0 0 1 20 18 H4 A2 2 0 0 1 2 16 V8 A2 2 0 0 1 4 6 Z",
    "M6 10 H6.05",
    "M10 10 H10.05",
    "M14 10 H14.05",
    "M18 10 H18.05",
    "M7 14 H17",
  ],
  lock: [
    "M5 11 H19 A2 2 0 0 1 21 13 V19 A2 2 0 0 1 19 21 H5 A2 2 0 0 1 3 19 V13 A2 2 0 0 1 5 11 Z",
    "M7 11 V7 A5 5 0 0 1 17 7 V11",
  ],
  unlock: [
    "M5 11 H19 A2 2 0 0 1 21 13 V19 A2 2 0 0 1 19 21 H5 A2 2 0 0 1 3 19 V13 A2 2 0 0 1 5 11 Z",
    "M7 11 V7 A5 5 0 0 1 16.5 4.8",
  ],
  gear: [
    circle(12, 12, 3),
    "M12 2.5 L13.4 4.8 A7.2 7.2 0 0 1 15.8 5.8 L18.4 5.2 L19.8 7.6 L18 9.6 A7.2 7.2 0 0 1 18 14.4 L19.8 16.4 L18.4 18.8 L15.8 18.2 A7.2 7.2 0 0 1 13.4 19.2 L12 21.5 L10.6 19.2 A7.2 7.2 0 0 1 8.2 18.2 L5.6 18.8 L4.2 16.4 L6 14.4 A7.2 7.2 0 0 1 6 9.6 L4.2 7.6 L5.6 5.2 L8.2 5.8 A7.2 7.2 0 0 1 10.6 4.8 Z",
  ],
  help: [
    circle(12, 12, 9),
    "M9.5 9.5 A2.55 2.55 0 0 1 14.5 10 C14.5 12 12 12.2 12 14",
    "M12 17.5 H12.05",
  ],
  eye: [
    "M2.5 12 C4.8 7.5 8.1 5.5 12 5.5 C15.9 5.5 19.2 7.5 21.5 12 C19.2 16.5 15.9 18.5 12 18.5 C8.1 18.5 4.8 16.5 2.5 12 Z",
    circle(12, 12, 2.75),
  ],
  copy: [
    "M11 9 H19 A2 2 0 0 1 21 11 V19 A2 2 0 0 1 19 21 H11 A2 2 0 0 1 9 19 V11 A2 2 0 0 1 11 9 Z",
    "M5 15 H4 A2 2 0 0 1 2 13 V5 A2 2 0 0 1 4 3 H12 A2 2 0 0 1 14 5 V6",
  ],
  paste: [
    "M9 3 H15 A1 1 0 0 1 16 4 V6 A1 1 0 0 1 15 7 H9 A1 1 0 0 1 8 6 V4 A1 1 0 0 1 9 3 Z",
    "M8 5 H6 A2 2 0 0 0 4 7 V19 A2 2 0 0 0 6 21 H12",
    "M16 5 H18 A2 2 0 0 1 20 7 V11",
    "M16 14 V20",
    "M13 17 L16 20 L19 17",
  ],
  trash: [
    "M3 6 H21",
    "M8 6 V4 A1 1 0 0 1 9 3 H15 A1 1 0 0 1 16 4 V6",
    "M19 6 L18 19 A2 2 0 0 1 16 21 H8 A2 2 0 0 1 6 19 L5 6",
    "M10 11 V17",
    "M14 11 V17",
  ],
  pin: [
    "M12 17 V22",
    "M7 4 H17",
    "M9 4 V9 L6 13 V15 H18 V13 L15 9 V4",
  ],
  star: [
    "M12 3 L14.9 8.9 L21.4 9.8 L16.7 14.4 L17.8 20.9 L12 17.8 L6.2 20.9 L7.3 14.4 L2.6 9.8 L9.1 8.9 Z",
  ],
  check: ["M5 12.5 L9.8 17.3 L19 8"],
  x: ["M6 6 L18 18", "M18 6 L6 18"],
  "chevron-down": ["M6 9 L12 15 L18 9"],
  "chevron-right": ["M9 6 L15 12 L9 18"],
  "arrow-left": ["M19 12 H5", "M11 6 L5 12 L11 18"],
  "external-link": [
    "M15 4 H20 V9",
    "M10 14 L20 4",
    "M18 13 V18 A2 2 0 0 1 16 20 H6 A2 2 0 0 1 4 18 V8 A2 2 0 0 1 6 6 H11",
  ],
  play: ["M7 4.5 L19.5 12 L7 19.5 Z"],
  pause: ["M7.5 5 V19", "M16.5 5 V19"],
  previous: ["M5 5 V19", "M19 5 L8 12 L19 19 Z"],
  next: ["M19 5 V19", "M5 5 L16 12 L5 19 Z"],
  stop: [
    "M6.5 5 H17.5 A1.5 1.5 0 0 1 19 6.5 V17.5 A1.5 1.5 0 0 1 17.5 19 H6.5 A1.5 1.5 0 0 1 5 17.5 V6.5 A1.5 1.5 0 0 1 6.5 5 Z",
  ],
  "circle-stop": [circle(12, 12, 9.5), "M9 9 H15 V15 H9 Z"],
  refresh: [
    "M20 5 V10 H15",
    "M19.2 14.5 A7.5 7.5 0 1 1 18.5 8.5 L20 10",
  ],
  plus: ["M12 5 V19", "M5 12 H19"],
  minus: ["M5 12 H19"],
  drag: [
    "M9 6 H9.05",
    "M9 12 H9.05",
    "M9 18 H9.05",
    "M15 6 H15.05",
    "M15 12 H15.05",
    "M15 18 H15.05",
  ],
  globe: [
    circle(12, 12, 9),
    "M3 12 H21",
    "M12 3 A13.5 13.5 0 0 1 12 21 A13.5 13.5 0 0 1 12 3",
  ],
  hash: ["M5 9 H19", "M5 15 H19", "M10 4 L8 20", "M16 4 L14 20"],
  edit: ["M16.5 4.5 A2.15 2.15 0 0 1 19.5 7.5 L9 18 L4 19.5 L5.5 14.5 Z"],
  share: [
    "M12 3 V15",
    "M8 7 L12 3 L16 7",
    "M5 12 V19 A2 2 0 0 0 7 21 H17 A2 2 0 0 0 19 19 V12",
  ],
  puzzle: [
    "M6 7 H9.5 A2 2 0 1 1 13.5 7 H18 A1 1 0 0 1 19 8 V11.5 A2 2 0 1 1 19 15.5 V19 A1 1 0 0 1 18 20 H14.5 A2 2 0 1 0 10.5 20 H6 A1 1 0 0 1 5 19 V8 A1 1 0 0 1 6 7 Z",
  ],
  power: ["M12 3 V11", "M17.6 6.4 A8 8 0 1 1 6.4 6.4"],
  sliders: [
    "M4 7 H9",
    "M13 7 H20",
    "M11 4.5 V9.5",
    "M4 17 H13",
    "M17 17 H20",
    "M15 14.5 V19.5",
  ],
  info: [circle(12, 12, 9), "M12 11 V16", "M12 8 H12.05"],
  alert: [
    "M10.4 4.2 L2.8 17.6 A1.8 1.8 0 0 0 4.4 20.3 H19.6 A1.8 1.8 0 0 0 21.2 17.6 L13.6 4.2 A1.8 1.8 0 0 0 10.4 4.2 Z",
    "M12 9.5 V13.5",
    "M12 16.8 H12.05",
  ],
  download: [
    "M12 4 V15",
    "M7.5 10.5 L12 15 L16.5 10.5",
    "M4 17 V19 A2 2 0 0 0 6 21 H18 A2 2 0 0 0 20 19 V17",
  ],
  image: [
    "M5 4 H19 A2 2 0 0 1 21 6 V18 A2 2 0 0 1 19 20 H5 A2 2 0 0 1 3 18 V6 A2 2 0 0 1 5 4 Z",
    circle(9, 9.5, 1.25),
    "M21 15.5 L16 10.5 L6 20",
  ],
  link: [
    "M10 13 A4.55 4.55 0 0 0 16.4 13.5 L19 10.9 A4.55 4.55 0 0 0 12.6 4.5 L11.2 5.9",
    "M14 11 A4.55 4.55 0 0 0 7.6 10.5 L5 13.1 A4.55 4.55 0 0 0 11.4 19.5 L12.8 18.1",
  ],
  mail: [
    "M4 5 H20 A2 2 0 0 1 22 7 V17 A2 2 0 0 1 20 19 H4 A2 2 0 0 1 2 17 V7 A2 2 0 0 1 4 5 Z",
    "M3 7 L12 13 L21 7",
  ],
  palette: [
    "M12 3 A9 9 0 0 0 12 21 A2.2 2.2 0 0 0 14.2 18.8 C14.2 18.1 13.9 17.5 13.9 16.9 A1.7 1.7 0 0 1 15.6 15.2 H17.5 A3.5 3.5 0 0 0 21 11.7 C21 6.8 17 3 12 3 Z",
    "M8 10 H8.05",
    "M12 7.5 H12.05",
    "M16 10 H16.05",
  ],
  grid: [
    "M4 4 H10 V10 H4 Z",
    "M14 4 H20 V10 H14 Z",
    "M4 14 H10 V20 H4 Z",
    "M14 14 H20 V20 H14 Z",
  ],
  bolt: ["M13 2 L3 14 H12 L11 22 L21 10 H12 L13 2 Z"],
  clock: [circle(12, 12, 9), "M12 7 V12 L15.5 14"],
  gauge: ["M21 12 A9 9 0 1 1 14.8 3.4"],
  "arrow-up": ["M12 19 V5", "M6 11 L12 5 L18 11"],
  "move-horizontal": ["M18 8 L22 12 L18 16", "M6 8 L2 12 L6 16", "M2 12 H22"],
} as const satisfies Record<string, readonly string[]>;

export type IconName = keyof typeof ICON_PATHS;
export const ICON_NAMES = Object.keys(ICON_PATHS) as IconName[];

const pathCache = new Map<string, Path2D>();

function getPath(d: string): Path2D {
  let cached = pathCache.get(d);
  if (!cached) {
    cached = new Path2D(d);
    pathCache.set(d, cached);
  }
  return cached;
}

function resolveTone(tone: IconTone): string {
  switch (tone) {
    case "foreground": return token("foreground");
    case "secondary": return token("secondary-foreground");
    case "muted": return token("muted-foreground");
    case "primary": return token("primary");
    case "success": return token("success");
    case "destructive": return token("destructive");
    case "on-blackout": return token("on-blackout");
  }
}

function resolveTrackTone(tone: RingTrackTone): string {
  switch (tone) {
    case "divider": return token("divider");
    case "muted": return token("muted");
    case "border": return token("border");
    case "island-border": return token("island-border");
    case "secondary": return token("secondary");
  }
}

export function Icon(p: {
  name: IconName;
  size?: number;
  tone?: IconTone;
  strokeWidth?: number;
  testID?: string;
  accessibilityLabel?: string;
  class?: string;
}) {
  const dimension = () => Math.max(0, Number.isFinite(p.size) ? p.size! : 16);
  return (
    <Canvas
      testID={p.testID}
      accessibilityLabel={p.accessibilityLabel}
      class={p.class}
      style={{ width: dimension(), height: dimension() }}
      draw={(cx, { width, height }) => {
        const scale = Math.min(width, height) / 24;
        if (!Number.isFinite(scale) || scale <= 0) return;
        const paths = ICON_PATHS[p.name];
        if (!paths) return;
        const opticalStroke = Math.min(2.35, Math.max(1.75, 1.15 / scale));
        cx.save();
        cx.translate((width - 24 * scale) / 2, (height - 24 * scale) / 2);
        cx.scale(scale, scale);
        cx.strokeStyle = resolveTone(p.tone ?? "foreground");
        cx.lineWidth = p.strokeWidth ?? opticalStroke;
        cx.lineCap = "round";
        cx.lineJoin = "round";
        for (const d of paths) {
          cx.stroke(getPath(d));
        }
        cx.restore();
      }}
    />
  );
}

export function Ring(p: {
  percent: number;
  size?: number;
  strokeWidth?: number;
  tone?: RingTone;
  trackTone?: RingTrackTone;
  label?: string;
  testID?: string;
  accessibilityLabel?: string;
}) {
  const dimension = () => Math.max(0, Number.isFinite(p.size) ? p.size! : 36);
  const stroke = () => (Number.isFinite(p.strokeWidth) && p.strokeWidth! > 0 ? p.strokeWidth! : 3);
  const clamped = () => Math.max(0, Math.min(100, Number.isFinite(p.percent) ? p.percent : 0));
  const labelToneClass = () => {
    switch (p.tone) {
      case "on-blackout": return "text-on-blackout";
      case "destructive": return "text-destructive";
      case "primary": return "text-primary";
      case "muted": return "text-muted-foreground";
      case "secondary": return "text-secondary-foreground";
      default: return "text-foreground";
    }
  };
  return (
    <View
      testID={p.testID}
      accessibilityLabel={p.accessibilityLabel ?? p.label ?? `${Math.round(clamped())}% remaining`}
      class="items-center justify-center"
      style={{ width: dimension(), height: dimension() }}
    >
      <Canvas
        style={{ width: dimension(), height: dimension() }}
        draw={(cx, { width, height }) => {
          const minDim = Math.min(width, height);
          if (!Number.isFinite(minDim) || minDim <= 0) return;
          const sw = Math.min(Math.max(0.5, stroke()), minDim / 2);
          const radius = Math.max(0.25, (minDim - sw) / 2);
          const centerX = width / 2;
          const centerY = height / 2;
          const pct = clamped();

          cx.save();
          cx.lineWidth = sw;
          cx.lineCap = "round";

          cx.beginPath();
          cx.strokeStyle = resolveTrackTone(p.trackTone ?? "divider");
          cx.arc(centerX, centerY, radius, 0, Math.PI * 2);
          cx.stroke();

          if (pct > 0) {
            const start = -Math.PI / 2;
            const end = start + (pct / 100) * Math.PI * 2;
            cx.beginPath();
            cx.strokeStyle = resolveTone(p.tone ?? "primary");
            cx.arc(centerX, centerY, radius, start, end);
            cx.stroke();
          }
          cx.restore();
        }}
      />
      <If when={p.label}>
        {text => (
          <View class="absolute inset-0 items-center justify-center">
            <Text class={`text-[10px] font-medium tabular-nums ${labelToneClass()}`}>{text()}</Text>
          </View>
        )}
      </If>
    </View>
  );
}
