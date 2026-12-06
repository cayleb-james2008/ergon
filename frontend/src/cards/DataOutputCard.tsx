import { lazy, Suspense } from "react";
import { BarChart3 } from "lucide-react";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { BarList } from "@/components/BarList/BarList";
import { Tag } from "@/parts";
import { scrubUserText, type DataOutputCardData } from "@/lib/v050";

// The chart library is large and few cards draw a chart: load it on first use.
const SparkAreaChart = lazy(() =>
  import("@/components/SparkChart/SparkChart").then((m) => ({ default: m.SparkAreaChart })),
);

export function DataOutputCard({ card }: { card: DataOutputCardData }) {
  const hasSeries = Array.isArray(card.series) && card.series.length > 0;
  const numericKey = hasSeries
    ? Object.keys(card.series[0]).find((k) => typeof card.series[0][k] === "number") || "value"
    : "value";
  const indexKey = hasSeries
    ? Object.keys(card.series[0]).find((k) => typeof card.series[0][k] === "string") || "label"
    : "label";

  const barItems = hasSeries
    ? card.series.slice(0, 6).map((item) => ({
        name: String(item[indexKey] ?? ""),
        value: Number(item[numericKey] ?? 0),
      }))
    : [];

  return (
    <section
      aria-label={`Data output: ${scrubUserText(card.title)}`}
      className="box-border w-full min-w-0 max-w-full overflow-hidden rounded-lg border border-hairline bg-surface p-4 shadow-card"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <BarChart3 className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
          <Tag k="research">{card.format}</Tag>
        </div>
        <span className="font-mono text-xs text-ink-3 tabular-nums">
          {card.rows.length > 0 ? `${card.rows.length} rows` : `${card.series.length} points`}
        </span>
      </div>

      <h3 className="mt-2.5 break-words text-ui font-medium text-ink [overflow-wrap:anywhere]">{scrubUserText(card.title)}</h3>
      {card.summary && (
        <p className="mt-1 break-words text-sm text-ink-2 [overflow-wrap:anywhere]">{scrubUserText(card.summary)}</p>
      )}

      {hasSeries && (card.format === "chart" || card.format === "metrics") && (
        <div className="mt-3 grid gap-4 border-t border-hairline pt-3 sm:grid-cols-2">
          <div className="flex flex-col gap-2">
            <span className="text-xs font-medium text-ink-2">Trend</span>
            <Suspense fallback={<div className="h-20 w-full" />}>
              <SparkAreaChart
                data={card.series}
                index={indexKey}
                categories={[numericKey]}
                colors={["blue"]}
                fill="none"
                className="h-20 w-full"
              />
            </Suspense>
          </div>
          <div className="flex flex-col gap-2">
            <span className="text-xs font-medium text-ink-2">Breakdown</span>
            <BarList data={barItems} />
          </div>
        </div>
      )}

      {card.columns.length > 0 && card.rows.length > 0 && (
        <div className="mt-3 overflow-x-auto border-t border-hairline pt-2">
          <Table>
            <TableHeader>
              <TableRow>
                {card.columns.map((col) => (
                  <TableHead key={col} className="text-xs font-medium text-ink-3">
                    {scrubUserText(col)}
                  </TableHead>
                ))}
              </TableRow>
            </TableHeader>
            <TableBody>
              {card.rows.slice(0, 12).map((row, rIdx) => (
                <TableRow key={rIdx}>
                  {row.map((cell, cIdx) => (
                    <TableCell
                      key={cIdx}
                      className={typeof cell === "number" ? "font-mono tabular-nums" : undefined}
                    >
                      {cell === null || cell === undefined ? "—" : scrubUserText(String(cell))}
                    </TableCell>
                  ))}
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </div>
      )}
    </section>
  );
}
