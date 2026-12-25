import {
  columnVisibilityFeature,
  createColumnHelper,
  createSortedRowModel,
  rowSortingFeature,
  sortFn_alphanumeric,
  sortFn_basic,
  tableFeatures,
  type SortFn,
} from "@tanstack/react-table";
import type { TableRowData } from "./types";
import { TABLE_COLUMNS } from "./consts";

/** 네트워크 테이블이 쓰는 기능만 등록한다. sortFns에 없는 이름은 열 정의에서 쓸 수 없다. */
export const networkTableFeatures = tableFeatures({
  columnVisibilityFeature,
  rowSortingFeature,
  sortedRowModel: createSortedRowModel(),
  sortFns: { alphanumeric: sortFn_alphanumeric, basic: sortFn_basic },
});

export type NetworkTableFeatures = typeof networkTableFeatures;

const columnHelper = createColumnHelper<NetworkTableFeatures, TableRowData>();

const gridSizeMap = Object.fromEntries(TABLE_COLUMNS.map((c) => [c.key, c.gridSize]));

const numericTimeDiff: SortFn<NetworkTableFeatures, TableRowData> = (rowA, rowB) => {
  const a = typeof rowA.original.timeDiff === "number" ? rowA.original.timeDiff : 0;
  const b = typeof rowB.original.timeDiff === "number" ? rowB.original.timeDiff : 0;
  return a - b;
};

export const columns = columnHelper.columns([
  columnHelper.accessor("authority", {
    id: "path",
    header: "Path",
    sortFn: "alphanumeric",
    meta: { gridSize: gridSizeMap.path },
  }),
  columnHelper.accessor((row) => row.transaction.request?.method ?? "", {
    id: "method",
    header: "Method",
    sortFn: "alphanumeric",
    meta: { gridSize: gridSizeMap.method },
  }),
  columnHelper.accessor((row) => row.transaction.response?.status ?? 0, {
    id: "status",
    header: "Status",
    sortFn: "basic",
    meta: { gridSize: gridSizeMap.status },
  }),
  columnHelper.accessor(
    (row) => (row.transaction.request?.body_size ?? 0) + (row.transaction.response?.body_size ?? 0),
    {
      id: "size",
      header: "Size",
      sortFn: "basic",
      meta: { gridSize: gridSizeMap.size },
    },
  ),
  columnHelper.accessor("timeDiff", {
    id: "time",
    header: "Time",
    sortFn: numericTimeDiff,
    meta: { gridSize: gridSizeMap.time },
  }),
  columnHelper.accessor((row) => row.requestTime ?? 0, {
    id: "timestamp",
    header: "Timestamp",
    sortFn: "basic",
    meta: { gridSize: gridSizeMap.timestamp },
  }),
  columnHelper.accessor((row) => row.transaction.request?.client_addr ?? "", {
    id: "client",
    header: "Client",
    sortFn: "alphanumeric",
    meta: { gridSize: gridSizeMap.client },
  }),
  columnHelper.display({
    id: "waterfall",
    header: "Waterfall",
    enableSorting: false,
    meta: { gridSize: gridSizeMap.waterfall },
  }),
]);
