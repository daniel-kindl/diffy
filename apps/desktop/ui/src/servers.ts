// The words of the servers dialog (O-01, Q86). The version and the user name
// come from the server, so the page only ever shows them as text.
export interface ServerInstance {
  url: string;
  provider: string;
  version: string;
  user: string;
  signed_in: boolean;
  /** The address is plain http: the token goes in clear text. */
  plain_http: boolean;
}

export function providerName(provider: string): string {
  return provider === "onedev" ? "OneDev" : provider;
}

/** One line about a server: its kind, its version and who is signed in. */
export function describeServer(i: ServerInstance): string {
  const who = i.signed_in ? `signed in as ${i.user}` : "signed out, add a new token";
  return `${providerName(i.provider)} ${i.version}, ${who}`;
}

/** The warning for a plain http address, or null. The list always shows it. */
export function plainHttpNote(i: ServerInstance): string | null {
  return i.plain_http ? "Plain http: the token is sent in clear text." : null;
}

/** What is missing before the form is sent, or null. Rust checks the rest. */
export function addProblem(url: string, token: string): string | null {
  if (url.trim() === "") return "Type the address of the server.";
  if (token.trim() === "") return "Type the access token.";
  return null;
}
