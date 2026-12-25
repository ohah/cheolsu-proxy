import { load } from "@tauri-apps/plugin-store";
import type { StateStorage } from "zustand/middleware";

const storeCache = new Map<string, Awaited<ReturnType<typeof load>>>();

async function getStore(name: string) {
  if (!storeCache.has(name)) {
    const store = await load(`${name}.json`, { defaults: {}, autoSave: true });
    storeCache.set(name, store);
  }
  return storeCache.get(name)!;
}

/** 스토어별로 마지막에 예약한 쓰기 */
const lastWrites = new Map<string, Promise<void>>();

/**
 * 같은 스토어의 쓰기를 호출한 순서대로 하나씩 실행한다.
 *
 * Tauri IPC는 동시에 보낸 요청의 처리 순서를 보장하지 않는다. 기다리지 않고 연달아 저장하면
 * 먼저 보낸 값이 나중에 기록되어 옛 상태가 파일에 남을 수 있다.
 */
function enqueueWrite(name: string, write: () => Promise<void>): Promise<void> {
  const previous = lastWrites.get(name) ?? Promise.resolve();
  const next = previous.catch(() => {}).then(write);
  lastWrites.set(name, next);
  return next;
}

export function createTauriStorage(): StateStorage {
  return {
    getItem: async (name: string): Promise<string | null> => {
      const store = await getStore(name);
      return (await store.get<string>("state")) ?? null;
    },
    setItem: (name: string, value: string): Promise<void> =>
      enqueueWrite(name, async () => {
        const store = await getStore(name);
        await store.set("state", value);
      }),
    removeItem: (name: string): Promise<void> =>
      enqueueWrite(name, async () => {
        const store = await getStore(name);
        await store.delete("state");
        await store.save();
      }),
  };
}
