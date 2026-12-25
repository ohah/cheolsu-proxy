import { describe, test, expect } from "bun:test";
import { act, renderHook } from "@testing-library/react";
import { useState } from "react";
import { useTable, type SortingState } from "@tanstack/react-table";
import type { HttpTransaction } from "@/entities/proxy";
import { type TableRowData, columns, networkTableFeatures } from "../model";

function row(
  id: string,
  authority: string,
  status: number,
  timeDiff: number | string,
): TableRowData {
  const transaction = {
    request: { id, method: "GET", body_size: 0 },
    response: { status, body_size: 0 },
  } as unknown as HttpTransaction;
  return {
    transaction,
    index: 0,
    timeDiff,
    authority,
    pathname: "/",
    isSelected: false,
  };
}

const data = [
  row("a", "host10.test", 200, 30),
  row("b", "host2.test", 500, "N/A"),
  row("c", "host1.test", 404, 5),
];

function renderTable() {
  return renderHook(() => {
    const [sorting, setSorting] = useState<SortingState>([]);
    return useTable({
      features: networkTableFeatures,
      data,
      columns,
      state: { sorting, columnVisibility: { client: false } },
      onSortingChange: setSorting,
    });
  });
}

/** 헤더를 누를 때마다의 행 순서 */
function orderAfterClicks(columnId: string, clicks: number): string {
  const { result } = renderTable();
  for (let i = 0; i < clicks; i += 1) {
    act(() => result.current.getColumn(columnId)?.getToggleSortingHandler()?.({}));
  }
  return result.current
    .getRowModel()
    .rows.map((r) => r.original.transaction.request?.id)
    .join("");
}

describe("network-table 정렬", () => {
  test("경로는 숫자를 고려한 오름차순부터, 세 번 누르면 원래 순서로 돌아온다", () => {
    expect([1, 2, 3].map((n) => orderAfterClicks("path", n))).toEqual(["cba", "abc", "abc"]);
  });

  test("상태 코드는 내림차순부터 정렬한다", () => {
    expect([1, 2].map((n) => orderAfterClicks("status", n))).toEqual(["bca", "acb"]);
  });

  test("시간은 숫자가 아닌 값을 0으로 보고 정렬한다", () => {
    expect([1, 2].map((n) => orderAfterClicks("time", n))).toEqual(["acb", "bca"]);
  });

  test("숨긴 열은 헤더에서 빠지고 Waterfall은 정렬할 수 없다", () => {
    const { result } = renderTable();
    const ids = result.current.getHeaderGroups()[0].headers.map((h) => h.column.id);
    expect(ids).not.toContain("client");
    expect(ids).toContain("path");
    expect(result.current.getColumn("waterfall")?.getCanSort()).toBe(false);
  });
});
