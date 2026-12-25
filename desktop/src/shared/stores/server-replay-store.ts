import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";
import { toast } from "sonner";
import { createTauriStorage } from "@/shared/lib/tauri-store-storage";
import { updateServerReplay, type ServerReplayEntry } from "@/shared/api/proxy";
import { createDebouncedSync } from "./create-debounced-sync";

interface ServerReplayStoreState {
  entries: ServerReplayEntry[];
  enabled: boolean;
  addEntry: (entry: ServerReplayEntry) => void;
  removeEntry: (id: string) => void;
  clearEntries: () => void;
  setEnabled: (enabled: boolean) => void;
  /** 데몬 이벤트(server_replay_updated)로 수신한 활성 엔트리를 반영할 때 사용.
   *  데몬에서 이미 반영된 상태이므로 syncToProxy를 호출하지 않는다. */
  setFromDaemon: (activeEntries: ServerReplayEntry[]) => void;
  syncToProxy: () => void;
}

const debouncedSync = createDebouncedSync();

export const useServerReplayStore = create<ServerReplayStoreState>()(
  persist(
    (set, get) => ({
      entries: [],
      enabled: false,

      addEntry: (entry: ServerReplayEntry) => {
        set((state) => {
          // 같은 method+url이 이미 있으면 교체
          const filtered = state.entries.filter(
            (e) => !(e.method === entry.method && e.url === entry.url),
          );
          return { entries: [...filtered, entry] };
        });
        get().syncToProxy();
      },

      removeEntry: (id: string) => {
        set((state) => ({
          entries: state.entries.filter((e) => e.id !== id),
        }));
        get().syncToProxy();
      },

      clearEntries: () => {
        set({ entries: [] });
        get().syncToProxy();
      },

      setEnabled: (enabled: boolean) => {
        set({ enabled });
        get().syncToProxy();
      },

      setFromDaemon: (activeEntries: ServerReplayEntry[]) => {
        set((state) => {
          // 데몬에는 켜진 엔트리만 있다. 비었다면 "꺼짐"으로만 표시하고 저장된 엔트리는 남긴다.
          if (activeEntries.length === 0) {
            return state.entries.length > 0 ? { enabled: false } : state;
          }
          if (state.enabled) return { entries: activeEntries };

          // 앱에서 꺼 둔 동안 외부(MCP/CLI)에서 추가한 경우: 꺼 둔 엔트리를 잃지 않도록 합친다.
          const activeIds = new Set(activeEntries.map((e) => e.id));
          const savedOnly = state.entries.filter((e) => !activeIds.has(e.id));
          return {
            entries: [...savedOnly, ...activeEntries],
            enabled: savedOnly.length === 0,
          };
        });
      },

      syncToProxy: () => {
        debouncedSync(async () => {
          try {
            const { entries, enabled } = get();
            await updateServerReplay(enabled ? entries : []);
          } catch (error) {
            console.error("Failed to sync server replay:", error);
            toast.error("Failed to sync server replay");
          }
        });
      },
    }),
    {
      name: "cheolsu-server-replay",
      storage: createJSONStorage(() => createTauriStorage()),
      onRehydrateStorage: () => (state) => {
        if (state?.enabled && state.entries.length) {
          state.syncToProxy();
        }
      },
    },
  ),
);
