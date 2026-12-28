// Can a pull request change the result of the Rust checks? rust.yml asks before it
// builds. The answer is "yes" for each path that is not known to be outside Rust, and
// for each push to main, which always runs every check.
//
//     node scripts/local/rust-scope.mjs   (in a checkout of the merge commit, depth 2)
//
// It writes `rust=true` or `rust=false` to GITHUB_OUTPUT.
import { execFileSync } from "node:child_process";
import { appendFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

/** The build of the app embeds ui/dist, which is not in Git, and no test reads it. */
const OUTSIDE = [/^apps\/desktop\/ui\//, /^docs\//, /^website\//, /\.md$/, /^scripts\//];

/** The scripts that the Rust jobs run. */
const INSIDE = ["scripts/local/apt-install.sh", "scripts/local/rust-scope.mjs"];

/** An empty list means that the change is not known. */
export function reachesRust(paths) {
  return paths.length === 0 || paths.some(inRust);
}

function inRust(path) {
  return INSIDE.includes(path) || !OUTSIDE.some((rule) => rule.test(path));
}

function changedPaths() {
  // Without rename detection a moved file gives its old and its new path.
  const args = ["diff", "--name-only", "--no-renames", "-z", "HEAD^1", "HEAD"];
  return execFileSync("git", args, { encoding: "utf8" }).split("\0").filter(Boolean);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const rust = process.env.GITHUB_EVENT_NAME !== "pull_request" || reachesRust(changedPaths());
  console.log(rust ? "The Rust checks run." : "Nothing in this change can reach the Rust checks.");
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `rust=${rust}\n`);
}
