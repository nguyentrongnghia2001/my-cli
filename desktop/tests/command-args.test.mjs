import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { parseCommandArgs } from "../src/lib/commandArgs.ts";

describe("parseCommandArgs", () => {
  it("returns empty array for empty or whitespace-only input", () => {
    assert.deepEqual(parseCommandArgs(""), []);
    assert.deepEqual(parseCommandArgs("   \t\n  "), []);
  });

  it("splits plain whitespace-separated flags and values", () => {
    assert.deepEqual(parseCommandArgs("--watch --port 8080"), [
      "--watch",
      "--port",
      "8080",
    ]);
  });

  it("preserves double-quoted arguments with spaces", () => {
    assert.deepEqual(parseCommandArgs('--msg "hello world" --count 2'), [
      "--msg",
      "hello world",
      "--count",
      "2",
    ]);
  });

  it("preserves Windows paths with backslashes and spaces inside double quotes", () => {
    assert.deepEqual(
      parseCommandArgs('--config "C:\\Program Files\\My App\\config.json" --run'),
      ["--config", "C:\\Program Files\\My App\\config.json", "--run"]
    );
  });

  it("preserves single-quoted strings and escaped double quotes", () => {
    assert.deepEqual(
      parseCommandArgs(`--expr 'a b c' --json "{\\"key\\": \\"val\\"}"`),
      ["--expr", "a b c", "--json", '{"key": "val"}']
    );
  });
});
