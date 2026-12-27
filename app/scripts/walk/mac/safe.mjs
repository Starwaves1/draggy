/** Says why a walk may not start on this Mac. macOS keeps the web view's storage by app identifier, whatever APPDATA says,
 * so a normal build would read the waiting messages of the person's own Draggy and move old chats out of it. */
import { execFileSync } from "node:child_process";
import { readFileSync, realpathSync } from "node:fs";
import { userInfo } from "node:os";
import path from "node:path";

const NORMAL = "com.draggy.app";
/** In the code of every build, and asked only when somebody turns on updates from main. */
const DEV_FEED = "/releases/download/build-latest-dev/";

/** The user's name comes from the system, so no variable can make another Mac pass for one of GitHub's. */
const isGitHubs = () => process.env.GITHUB_ACTIONS === "true" && process.env.RUNNER_ENVIRONMENT === "github-hosted" && userInfo().username === "runner";

export function whyNot(program, githubs = isGitHubs()) {
  if (githubs) return "";
  const rule = `Outside GitHub's Macs a walk needs a build with an identifier of its own and no updater address (see HOWTO.md).`;
  const real = realpathSync(program);
  const info = path.join(path.dirname(real), "../Info.plist");
  let identifier = "";
  try {
    identifier = execFileSync("plutil", ["-extract", "CFBundleIdentifier", "raw", "-o", "-", info], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  } catch {
    // Said below: a program without an identifier can't be told from the normal one.
  }
  if (!identifier) return `Not started: ${real} is not inside an app with a CFBundleIdentifier. ${rule}`;
  if (identifier.toLowerCase() === NORMAL) return `Not started: this build is called ${NORMAL}, like the Draggy people use, and would open that one's waiting messages and old chats. ${rule}`;
  const feed = (readFileSync(real, "latin1").match(/https?:\/\/[\x21-\x7e]{1,200}?latest[\w-]*\.json/g) ?? []).find((address) => !address.includes(DEV_FEED));
  if (feed) return `Not started: this build looks for updates at ${feed} and could replace itself with the normal Draggy. ${rule}`;
  return "";
}
