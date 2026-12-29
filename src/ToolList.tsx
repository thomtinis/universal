import { createSignal, For, Show } from "solid-js";
import { PageIcon, ToolBadge } from "./Icon";
import { openTool } from "./navigation";
import { favouriteTools, recentTools } from "./savedTools";
import { activeTools } from "./store";
import { categories, searchTools, type Tool } from "./tools/index.ts";
import type { Category } from "./tools/tool.ts";

type OpenTool = (id: string) => void;

const contents: Record<Category, string> = {
  Images: "Convert, edit, capture and colors",
  Documents: "PDF, Word, e-books and text files",
  Video: "Convert, cut and make GIFs",
  Audio: "Convert, trim, tags and volume",
  Files: "Sort, pack, protect and automate",
  Developer: "Code, data and tables",
  "Everyday utilities": "Text, time, money and reading aids",
};

export function Home(props: { onOpen: OpenTool; onCategory: (category: Category) => void }) {
  const [query, setQuery] = createSignal("");
  const found = () => searchTools(query(), activeTools());

  return (
    <div class="tool-lists">
      <div class="search">
        <PageIcon name="Results" />
        <input
          type="search"
          aria-label="Search tools"
          placeholder={`Search ${activeTools().length} tools`}
          value={query()}
          onInput={(event) => setQuery(event.target.value)}
        />
      </div>
      <Show
        when={query().trim()}
        fallback={
          <>
            <ToolGroup title="Favourites" tools={favouriteTools()} onOpen={props.onOpen} />
            <ToolGroup title="Recently used" tools={recentTools()} onOpen={props.onOpen} />
            <section>
              <h2>All tools</h2>
              <div class="cards">
                <For each={categories}>
                  {(category) => (
                    <button class="card group" onClick={() => props.onCategory(category)}>
                      <span class="badge" data-category={category}>
                        <PageIcon name={category} size={20} />
                      </span>
                      <strong>{category}</strong>
                      <span class="about">{contents[category]}</span>
                      <span class="count">{activeTools().filter((tool) => tool.category === category).length}</span>
                    </button>
                  )}
                </For>
              </div>
            </section>
          </>
        }
      >
        <ToolGroup title="Results" tools={found()} onOpen={props.onOpen} />
        <Show when={found().length === 0}>
          <p role="status">No tool matches your search.</p>
        </Show>
      </Show>
    </div>
  );
}

export function CategoryTools(props: { category: Category; onOpen: OpenTool }) {
  return (
    <ToolGroup
      tools={activeTools().filter((tool) => tool.category === props.category)}
      onOpen={props.onOpen}
    />
  );
}

function ToolGroup(props: { title?: string; tools: readonly Tool[]; onOpen: OpenTool }) {
  return (
    <Show when={props.tools.length}>
      <section>
        <Show when={props.title}>
          <h2 data-category={props.title}>
            <PageIcon name={props.title!} />
            {props.title}
          </h2>
        </Show>
        <div class="cards">
          <For each={props.tools}>
            {(tool) => (
              <button class="card" onClick={() => props.onOpen(tool.id)}>
                <ToolBadge id={tool.id} category={tool.category} />
                <strong>{tool.name}</strong>
                <span class="about">{tool.description}</span>
              </button>
            )}
          </For>
        </div>
      </section>
    </Show>
  );
}

const kindsOfFile: readonly [RegExp, Category][] = [
  [/\.(png|jpe?g|webp|gif|bmp|tiff?|avif|heic|svg|ico)$/i, "Images"],
  [/\.(pdf|docx?|xlsx|pptx|odt|epub|md|html?|txt)$/i, "Documents"],
  [/\.(mp3|wav|flac|aac|m4a|ogg|opus|wma|aiff)$/i, "Audio"],
  [/\.(mp4|mkv|mov|avi|webm|wmv|gif)$/i, "Video"],
];

export function FileTools(props: { path: string }) {
  const groups = () => [...kindsOfFile.flatMap(([pattern, category]) => (pattern.test(props.path) ? [category] : [])), "Files", "Everyday utilities"];
  const fitting = () =>
    activeTools()
      .filter((tool) => groups().includes(tool.category) && (tool.form?.fields.some(({ kind }) => kind === "path" || kind === "paths") || (tool.id === "image-editor" && groups()[0] === "Images")))
      .toSorted((a, b) => groups().indexOf(a.category) - groups().indexOf(b.category));
  return (
    <div class="tool-lists">
      <p class="path">{props.path}</p>
      <ToolGroup title="Open this file with" tools={fitting()} onOpen={(id) => openTool(id, [props.path])} />
    </div>
  );
}
