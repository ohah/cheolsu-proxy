import { describe, test, expect, beforeEach, mock } from "bun:test";
import "../../test/mocks/tauri";

import { invoke } from "@tauri-apps/api/core";

import type { InterceptRule } from "../../src/entities/intercept-rule";
import {
  registerRuleStore,
  syncAllRulesToProxy,
  _resetForTest,
} from "../../src/shared/stores/sync-rules";

function createBlockRule(id: string): InterceptRule {
  return {
    id,
    name: `Rule ${id}`,
    enabled: true,
    pattern: "*.example.com/*",
    method: null,
    action: { type: "block", status_code: 403, body: "" },
  };
}

function createMapLocalRule(id: string): InterceptRule {
  return {
    id,
    name: `Map ${id}`,
    enabled: true,
    pattern: "*.api.com/*",
    method: null,
    action: { type: "map_local", file_path: "/tmp/mock.json", status_code: 200, headers: {} },
  };
}

function sentRuleIds(): string[] {
  const { calls } = (invoke as ReturnType<typeof mock>).mock;
  return calls[calls.length - 1][1].rules.map((r: InterceptRule) => r.id);
}

describe("syncAllRulesToProxy", () => {
  beforeEach(() => {
    _resetForTest();
    (invoke as ReturnType<typeof mock>).mockClear();
  });

  test("여러 스토어의 규칙을 등록 순서대로 합쳐서 전송", async () => {
    registerRuleStore(() => ({
      rules: [createBlockRule("intercept-1"), createBlockRule("mcp_0")],
    }));
    registerRuleStore(() => ({ rules: [createMapLocalRule("map-1")] }));

    await syncAllRulesToProxy();

    expect(invoke).toHaveBeenCalledWith("update_intercept_rules_v2", expect.anything());
    expect(sentRuleIds()).toEqual(["intercept-1", "mcp_0", "map-1"]);
  });

  test("스토어에서 지운 규칙은 다시 보내지 않는다", async () => {
    let rules = [createBlockRule("keep"), createBlockRule("deleted")];
    registerRuleStore(() => ({ rules }));
    await syncAllRulesToProxy();

    rules = rules.filter((r) => r.id !== "deleted");
    await syncAllRulesToProxy();

    expect(sentRuleIds()).toEqual(["keep"]);
  });

  test("규칙을 모두 지우면 빈 목록을 보낸다", async () => {
    registerRuleStore(() => ({ rules: [] }));

    await syncAllRulesToProxy();

    expect(sentRuleIds()).toEqual([]);
  });
});
