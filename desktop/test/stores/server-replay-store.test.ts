import { describe, test, expect, beforeEach } from "bun:test";
import "../../test/mocks/tauri";

import type { ServerReplayEntry } from "../../src/shared/api/proxy";

async function getStore() {
  const { useServerReplayStore } = await import("../../src/shared/stores/server-replay-store");
  return useServerReplayStore;
}

function entry(id: string): ServerReplayEntry {
  return { id, method: "GET", url: `https://api.test/${id}`, status: 200, headers: {} };
}

async function applyFromDaemon(
  before: { entries: ServerReplayEntry[]; enabled: boolean },
  active: ServerReplayEntry[],
) {
  const store = await getStore();
  store.setState(before);
  store.getState().setFromDaemon(active);
  const { entries, enabled } = store.getState();
  return { ids: entries.map((e) => e.id), enabled };
}

describe("server-replay-store setFromDaemon", () => {
  beforeEach(async () => {
    (await getStore()).setState({ entries: [], enabled: false });
  });

  test("비어 있던 앱은 외부에서 추가한 엔트리를 켜진 상태로 보여준다", async () => {
    const result = await applyFromDaemon({ entries: [], enabled: false }, [entry("sr_0")]);
    expect(result).toEqual({ ids: ["sr_0"], enabled: true });
  });

  test("켜져 있으면 데몬의 목록을 그대로 따른다", async () => {
    const before = { entries: [entry("app"), entry("removed")], enabled: true };
    const result = await applyFromDaemon(before, [entry("app"), entry("sr_0")]);
    expect(result).toEqual({ ids: ["app", "sr_0"], enabled: true });
  });

  test("꺼 둔 엔트리가 있으면 잃지 않고 외부 엔트리와 합친다", async () => {
    const before = { entries: [entry("saved")], enabled: false };
    const result = await applyFromDaemon(before, [entry("sr_0")]);
    expect(result).toEqual({ ids: ["saved", "sr_0"], enabled: false });
  });

  test("앱에서 끄면 돌아오는 빈 목록이 저장된 엔트리를 지우지 않는다", async () => {
    const result = await applyFromDaemon({ entries: [entry("saved")], enabled: false }, []);
    expect(result).toEqual({ ids: ["saved"], enabled: false });
  });

  test("외부에서 전체 삭제하면 엔트리는 남기고 꺼짐으로 표시한다", async () => {
    const result = await applyFromDaemon({ entries: [entry("app")], enabled: true }, []);
    expect(result).toEqual({ ids: ["app"], enabled: false });
  });

  test("앱에서 마지막 엔트리를 지워도 켜짐 상태를 유지한다", async () => {
    const result = await applyFromDaemon({ entries: [], enabled: true }, []);
    expect(result).toEqual({ ids: [], enabled: true });
  });
});
