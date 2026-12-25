import { updateInterceptRules } from "@/shared/api/proxy";
import type { InterceptRule } from "@/entities/intercept-rule";

type StoreGetter = () => { rules: InterceptRule[] };

const ruleGetters: StoreGetter[] = [];

export function registerRuleStore(getter: StoreGetter) {
  ruleGetters.push(getter);
}

/** 테스트용: 모듈 상태 초기화 */
export function _resetForTest() {
  ruleGetters.length = 0;
}

/**
 * 인터셉트 규칙과 맵 규칙을 합쳐 데몬에 보낸다. 데몬에서는 한 목록이고, 항상 전체를 보내 갱신한다.
 *
 * 외부(MCP/CLI/TUI)에서 추가한 규칙도 변경 이벤트를 받을 때 스토어에 들어오므로 함께 전송된다.
 * 스토어에 없는 규칙은 앱에서 지운 규칙이니 되살리지 않는다.
 */
export async function syncAllRulesToProxy() {
  await updateInterceptRules(ruleGetters.flatMap((getter) => getter().rules));
}
