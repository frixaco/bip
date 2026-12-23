import { host, signal, type HostValue } from "nsh";

export { Canvas, List, mount, signal, Text, View } from "nsh";
export { Button, Input } from "nsh/base";

// This module is a chunk in the extension's VM. The host owns the namespace:
// callers never send an extension id, path, or another engine's channel.
const values = signal<Record<string, HostValue>>({});
host.on<Record<string, HostValue>>("bip.state", next => values.set(next));
host.post("bip.subscribe");

/** A shared scalar, retained for this extension until Bip quits. */
function state<T extends number | boolean | string>(key: string, initial: T) {
  const read = () => {
    const value = values()[key];
    return typeof value === typeof initial ? value as T : initial;
  };
  return Object.assign(read, {
    set: (value: T) => host.call<void>("bip.set", { key, value }),
  });
}

export const bip = { state, onPress: (press: () => void) => host.on("bip.press", press) };
