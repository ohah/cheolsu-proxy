import { describe, test, expect, mock } from "bun:test";
import "../../test/mocks/tauri";

import { load } from "@tauri-apps/plugin-store";
import { createTauriStorage } from "../../src/shared/lib/tauri-store-storage";

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** 쓰기마다 정해진 시간이 걸리는 저장소. 실제 Tauri IPC처럼 먼저 보낸 쓰기가 늦게 끝날 수 있다. */
function mockStoreWithDelays(delays: number[], failures: boolean[] = []) {
  const written: unknown[] = [];
  (load as ReturnType<typeof mock>).mockImplementationOnce(() =>
    Promise.resolve({
      get: () => Promise.resolve(null),
      set: async (_key: string, value: unknown) => {
        const fail = failures.shift();
        await sleep(delays.shift() ?? 0);
        if (fail) throw new Error("쓰기 실패");
        written.push(value);
      },
    }),
  );
  return written;
}

describe("tauri-store-storage", () => {
  test("연달아 저장하면 먼저 보낸 쓰기가 느려도 마지막 값이 남는다", async () => {
    const written = mockStoreWithDelays([20, 0]);
    const storage = createTauriStorage();
    await storage.getItem("order-test");

    await Promise.all([
      storage.setItem("order-test", "first"),
      storage.setItem("order-test", "second"),
    ]);

    expect(written).toEqual(["first", "second"]);
  });

  test("앞선 쓰기가 실패해도 다음 쓰기는 진행한다", async () => {
    const written = mockStoreWithDelays([0, 0], [true, false]);
    const storage = createTauriStorage();
    await storage.getItem("failure-test");

    const first = Promise.resolve(storage.setItem("failure-test", "first"));
    const second = storage.setItem("failure-test", "second");

    await expect(first).rejects.toThrow("쓰기 실패");
    await second;
    expect(written).toEqual(["second"]);
  });
});
