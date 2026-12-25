import { bip } from "@bip/api";
import { refreshSnapshot } from "./shared";

bip.action(async () => {
  await refreshSnapshot();
});
