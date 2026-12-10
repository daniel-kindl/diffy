// The data folder of this run (A-01). Rust selects it at start: the app data
// folder of the OS, or a portable `diffy-data` folder next to the app. When
// there is none, the page tells the person, because Diffy saves no sessions,
// reviews or profiles.

/**
 * The status text for the answer of `data_folder`, or the empty text when
 * there is a data folder. `failed` is the error of the call: Rust gives the
 * reason as the error when there is no data folder.
 */
export function dataFolderProblem(answer: unknown, failed: unknown): string {
  if (failed !== undefined) {
    return typeof failed === "string" && failed !== "" ? failed : String(failed);
  }
  if (typeof answer === "object" && answer !== null) {
    const v = answer as Record<string, unknown>;
    if ((v.mode === "app_data" || v.mode === "portable") && typeof v.path === "string") return "";
  }
  return "Diffy did not get its data folder. Diffy saves no sessions, reviews or profiles in this run.";
}
