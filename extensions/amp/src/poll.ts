import { bip } from "@bip/api";
import { pollThreads } from "./shared";

bip.action(async () => {
  await pollThreads();
});
