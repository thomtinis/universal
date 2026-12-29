import Papa from "papaparse";
import { createMemo, createSignal, For, Show } from "solid-js";
import { decodeText, readBytes } from "../tools/textFiles.ts";

const PAGE_ROWS = 200;
const collator = new Intl.Collator(undefined, { numeric: true });

export function CsvViewer() {
  const [table, setTable] = createSignal<{ header: string[]; rows: string[][] }>({ header: [], rows: [] }, { equals: false });
  const [filter, setFilter] = createSignal("");
  const [sort, setSort] = createSignal({ column: -1, descending: false });
  const [page, setPage] = createSignal(0);
  const [problem, setProblem] = createSignal("");

  const visible = createMemo(() => {
    const wanted = filter().toLowerCase();
    const rows = table().rows.filter((row) => !wanted || row.some((cell) => cell.toLowerCase().includes(wanted)));
    const { column, descending } = sort();
    if (column >= 0) rows.sort((a, b) => collator.compare(a[column] ?? "", b[column] ?? "") * (descending ? -1 : 1));
    return rows;
  });
  const pages = () => Math.max(1, Math.ceil(visible().length / PAGE_ROWS));

  async function open(picked?: File) {
    if (!picked) return;
    setProblem("");
    try {
      const text = decodeText(await readBytes(picked)).replace(/^\uFEFF/, "");
      const [header = [], ...rows] = Papa.parse<string[]>(text, { skipEmptyLines: "greedy" }).data;
      setSort({ column: -1, descending: false });
      setPage(0);
      setTable({ header, rows });
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    }
  }

  function sortBy(column: number) {
    setSort({ column, descending: sort().column === column && !sort().descending });
    setPage(0);
  }

  return (
    <div class="tool wide">
      <label class="field">
        CSV file
        <input type="file" accept=".csv,.tsv,.txt" onChange={(event) => open(event.target.files?.[0])} />
      </label>
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <Show when={table().header.length}>
        <input
          type="search"
          aria-label="Filter rows"
          placeholder="Filter rows"
          onInput={(event) => {
            setFilter(event.target.value);
            setPage(0);
          }}
        />
        <div class="row">
          <button disabled={page() === 0} onClick={() => setPage(page() - 1)}>
            Previous
          </button>
          <span role="status">
            {visible().length} rows, page {page() + 1} of {pages()}
          </span>
          <button disabled={page() + 1 >= pages()} onClick={() => setPage(page() + 1)}>
            Next
          </button>
        </div>
        <div class="table">
          <table>
            <thead>
              <tr>
                <For each={table().header}>
                  {(name, index) => (
                    <th aria-sort={sort().column === index() ? (sort().descending ? "descending" : "ascending") : undefined}>
                      <button onClick={() => sortBy(index())}>{name || `Column ${index() + 1}`}</button>
                    </th>
                  )}
                </For>
              </tr>
            </thead>
            <tbody>
              <For each={visible().slice(page() * PAGE_ROWS, (page() + 1) * PAGE_ROWS)}>
                {(row) => (
                  <tr>
                    <For each={table().header}>{(_, index) => <td>{row[index()]}</td>}</For>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </Show>
    </div>
  );
}
