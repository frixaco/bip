import { List, resource, Text, View } from "nsh";
import { Button } from "nsh/base";
import { Extensions, ExtensionSurface } from "bip-native";
import { profile } from "../../state/profile";

const button = "rounded-lg px-3 py-2 hover:bg-keycap focus-visible:bg-accent active:opacity-70";

/** The palette owns navigation; discovery never starts an extension. */
export function ManageExtensions(p: { onOpen: (command: string) => void; onChange?: () => void }) {
  const catalog = resource(profile, () => Extensions.list());
  function refresh() {
    catalog.refetch();
    p.onChange?.();
  }
  return (
    <View class="flex-1">
      <View class="flex-row items-center px-4 py-2 border-b border-border">
        <Text class="flex-1 text-sm text-muted-foreground">{catalog.loading() ? "Reading manifests…" : "Changes apply until Bip quits"}</Text>
        <Button class={button} onPress={refresh}><Text class="text-sm text-foreground">Refresh</Text></Button>
      </View>
      <If when={catalog.error()}><Text class="p-4 text-destructive">{String(catalog.error())}</Text></If>
      <List each={catalog() ?? []} keyExtractor={row => row.name} estimatedItemSize={80} class="flex-1">
        {row => (
          <View class="px-4 py-3 gap-1 border-b border-border">
            <View class="flex-row items-center gap-2">
              <Text class="flex-1 font-semibold text-foreground">{row().title}</Text>
              <If when={row().commands.length + row().launcher.length + row().island.length > 0}>
                <Button class={button} onPress={() => { Extensions.setEnabled(row().name, !row().enabled); refresh(); }}>
                  <Text class="text-sm text-muted-foreground">{row().enabled ? "Disable" : "Enable"}</Text>
                </Button>
              </If>
            </View>
            <If when={row().error}><Text class="text-sm text-destructive">{row().error}</Text></If>
            <If when={row().enabled}>
              <Each of={row().commands} key={command => command.id}>
                {command => <Button class={button} onPress={() => p.onOpen(command().id)}>
                  <Text class="text-sm text-primary">{command().title}</Text>
                </Button>}
              </Each>
            </If>
          </View>
        )}
      </List>
    </View>
  );
}

export function ExtensionView(p: { command: string }) {
  return (
    <View class="flex-1">
      <ExtensionSurface command={p.command} class="flex-1" />
      <Button class={`${button} self-end mr-2 mb-1`} onPress={() => Extensions.reload(p.command.slice(4).split("/")[0])}>
        <Text class="text-sm text-muted-foreground">Reload</Text>
      </Button>
    </View>
  );
}
