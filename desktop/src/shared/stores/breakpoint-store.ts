import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";
import { createTauriStorage } from "@/shared/lib/tauri-store-storage";
import type {
  BreakpointRule,
  BreakpointAction,
  PendingBreakpoint,
  BreakpointStoreState,
} from "@/entities/breakpoint";
import {
  updateBreakpointRules,
  resolveBreakpoint as resolveBreakpointApi,
} from "@/shared/api/proxy";
import { toast } from "sonner";
import { createDebouncedSync } from "./create-debounced-sync";

const debouncedSync = createDebouncedSync();

export const useBreakpointStore = create<BreakpointStoreState>()(
  persist(
    (set, get) => ({
      rules: [],
      pendingBreakpoints: [],

      addRule: (rule: BreakpointRule) => {
        set((state) => ({ rules: [...state.rules, rule] }));
        get().syncToProxy();
      },

      removeRule: (id: string) => {
        set((state) => ({
          rules: state.rules.filter((r) => r.id !== id),
        }));
        get().syncToProxy();
      },

      toggleRule: (id: string) => {
        set((state) => ({
          rules: state.rules.map((r) => (r.id === id ? { ...r, enabled: !r.enabled } : r)),
        }));
        get().syncToProxy();
      },

      clearRules: () => {
        set({ rules: [] });
        get().syncToProxy();
      },

      setRules: (rules: BreakpointRule[]) => {
        set({ rules });
      },

      addPendingBreakpoint: (bp: PendingBreakpoint) => {
        set((state) => {
          const exists = state.pendingBreakpoints.some((existing) => existing.id === bp.id);
          if (exists) return state;
          return { pendingBreakpoints: [...state.pendingBreakpoints, bp] };
        });
      },

      removePendingBreakpoint: (id: string) => {
        set((state) => ({
          pendingBreakpoints: state.pendingBreakpoints.filter((bp) => bp.id !== id),
        }));
      },

      resolveBreakpoint: async (id: string, action: BreakpointAction) => {
        await resolveBreakpointApi(id, action);
        set((state) => ({
          pendingBreakpoints: state.pendingBreakpoints.filter((bp) => bp.id !== id),
        }));
      },

      syncToProxy: () => {
        debouncedSync(async () => {
          try {
            const { rules } = get();
            await updateBreakpointRules(rules);
          } catch (error) {
            console.error("Failed to sync breakpoint rules:", error);
            toast.warning("Failed to sync rules to proxy. Is the proxy running?");
          }
        });
      },
    }),
    {
      name: "cheolsu-breakpoint-rules",
      storage: createJSONStorage(() => createTauriStorage()),
      // 저장된 규칙은 프록시를 시작할 때 Rust(start_proxy_v2)가 데몬의 규칙과 합쳐서 올린다.
      // 여기서 따로 보내면 앱이 꺼진 동안 외부(MCP/CLI/TUI)에서 추가한 규칙을 덮어쓴다.
      partialize: (state) => ({ rules: state.rules }),
    },
  ),
);
