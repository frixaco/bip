import { bip, Button, mount, Text, View } from "@bip/api";

function Tally() {
  const count = bip.state<number>("count", 0);
  return (
    <View class="flex-1 items-center justify-center gap-4">
      <Text class="text-[48px] font-semibold text-foreground">{count()}</Text>
      <View class="flex-row gap-3">
        <Button onPress={() => count.set(0)} class="rounded-lg bg-muted px-4 py-2 focus-visible:bg-accent">
          <Text class="text-foreground">Reset</Text>
        </Button>
        <Button onPress={() => count.set(count() + 1)} class="rounded-lg bg-primary px-4 py-2 active:opacity-70">
          <Text class="text-primary-foreground">Add one</Text>
        </Button>
      </View>
    </View>
  );
}

mount(Tally);
