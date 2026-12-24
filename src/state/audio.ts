export type AudioDevice = { id: number; name: string; bluetooth: boolean };

export type AudioApp = {
  id: string;
  name: string;
  playing: boolean;
  volume: number;
  muted: boolean;
  tapped: boolean;
  can_mix: boolean;
  warning: string | null;
};

export type AudioSnapshot = {
  outputs: AudioDevice[];
  selected: number | null;
  volume: number | null;
  can_set_volume: boolean;
  muted: boolean | null;
  can_mute: boolean;
  apps: AudioApp[];
  warning: string | null;
};

export type AudioAction = "output" | "volume" | "mute" | "app-volume" | "app-mute" | "reset";
export type AudioDraft = { key: string; value: number };
