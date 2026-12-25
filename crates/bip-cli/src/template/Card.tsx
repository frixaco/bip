import { bip, Button, cleanup, mount, Text, ui, View } from "@bip/api";

function Card() {
  const count = bip.state<number>("count", 0);
  const increment = () => void count.set(count() + 1);
  cleanup(bip.onPress(increment));

  if (bip.surface.kind === "island") {
    return (
      <Button
        onPress={increment}
        accessibilityLabel="Increment {{title}}"
        class="flex-1 h-full p-3.5 justify-between hover:bg-on-blackout/5 active:opacity-80"
      >
        <Text class={ui.islandHeading}>{{title}}</Text>
        <View class="flex-row items-baseline justify-between gap-2">
          <Text class="text-[22px] font-semibold text-on-blackout tabular-nums">{count()}</Text>
          <Text class="text-[16px] font-medium text-primary">+</Text>
        </View>
      </Button>
    );
  }

  return (
    <Button
      onPress={increment}
      accessibilityLabel="Increment {{title}}"
      class="flex-1 h-full flex-row items-center px-3 gap-2 hover:bg-keycap active:bg-accent"
    >
      <View class="flex-1 min-w-0">
        <Text class="text-[12px] text-muted-foreground line-clamp-1">{{title}}</Text>
        <Text class="text-lg font-semibold text-foreground tabular-nums">{count()}</Text>
      </View>
      <Text class="text-xl font-medium text-primary">+</Text>
    </Button>
  );
}

mount(Card);
