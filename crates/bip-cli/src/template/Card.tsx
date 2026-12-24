import { bip, Button, mount, Text, View } from "@bip/api";

function Card() {
  const count = bip.state<number>("count", 0);
  const increment = () => count.set(count() + 1);
  bip.onPress(increment);
  return <Button onPress={increment} accessibilityLabel="Increment {{title}}"
    class="flex-1 flex-row items-center px-3 gap-2 hover:bg-keycap active:bg-accent">
    <View class="flex-1">
      <Text class="text-[12px] text-muted-foreground">{{title}}</Text>
      <Text class="text-lg font-semibold text-foreground">{count()}</Text>
    </View>
    <Text class="text-xl font-medium text-primary">+</Text>
  </Button>;
}

mount(Card);
