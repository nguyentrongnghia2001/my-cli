/**
 * Parse a command-line argument string into individual arguments while preserving
 * quoted substrings and Windows-style path backslashes.
 */
export function parseCommandArgs(raw: string): string[] {
  const args: string[] = [];
  let current = "";
  let inQuotes: '"' | "'" | null = null;
  let hasToken = false;

  for (let i = 0; i < raw.length; i += 1) {
    const ch = raw[i];

    if (inQuotes === "'") {
      if (ch === "'") {
        inQuotes = null;
      } else {
        current += ch;
      }
      continue;
    }

    if (inQuotes === '"') {
      if (ch === "\\") {
        const next = raw[i + 1];
        if (next === '"') {
          current += '"';
          i += 1;
          continue;
        }
        if (next === "\\" && raw[i + 2] === '"') {
          current += "\\";
          i += 1;
          continue;
        }
        current += ch;
        continue;
      }
      if (ch === '"') {
        inQuotes = null;
      } else {
        current += ch;
      }
      continue;
    }

    if (/\s/.test(ch)) {
      if (hasToken) {
        args.push(current);
        current = "";
        hasToken = false;
      }
      continue;
    }

    hasToken = true;
    if (ch === '"' || ch === "'") {
      inQuotes = ch;
    } else {
      current += ch;
    }
  }

  if (hasToken) {
    args.push(current);
  }

  return args;
}
