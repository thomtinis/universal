import { createSignal, For, onMount, Show } from "solid-js";
import { Dynamic } from "solid-js/web";
import { startAutomation } from "./automation";
import { FormToolView } from "./FormToolView";
import { PageIcon, ToolBadge } from "./Icon";
import { ImageTool } from "./ImageTool";
import { closeTool, fileToOpen, openTool, toolId } from "./navigation";
import { isFavourite, toggleFavourite } from "./savedTools";
import { watching } from "./screens/Clipboard";
import { screens } from "./screens";
import { Store } from "./screens/Store";
import { activeTools, appUpdate, checksUpdates, packageUpdates, saveChecksUpdates, startStore } from "./store";
import { chooseTheme, theme, themes } from "./theme";
import { CategoryTools, FileTools, Home } from "./ToolList";
import { categories } from "./tools/index.ts";

const pages = ["Home", ...categories, "Store", "Settings"] as const;
type Page = (typeof pages)[number];

const themeLabels = { system: "Use system setting", light: "Light", dark: "Dark" };

export function App() {
  const [page, setPage] = createSignal<Page>("Home");
  const tool = () => activeTools().find((candidate) => candidate.id === toolId());
  const category = () => categories.find((candidate) => candidate === page());

  onMount(() => {
    const started = startStore().catch(() => {});
    void started.then(startAutomation).catch(() => {});
  });

  function openPage(next: Page) {
    closeTool();
    setPage(next);
  }

  return (
    <>
      <nav aria-label="Main">
        <strong>
          <svg viewBox="0 0 256 256" width="30" height="30" aria-hidden="true">
            <rect width="256" height="256" rx="56" fill="#3457d5" />
            <path d="M78 66v56a50 50 0 0 0 100 0V66" fill="none" stroke="#ffffff" stroke-width="28" stroke-linecap="round" />
          </svg>
          <span>UNIVERSAL</span>
        </strong>
        <For each={pages}>
          {(name) => (
            <button title={name} data-category={name} aria-current={(tool()?.category ?? page()) === name ? "page" : undefined} onClick={() => openPage(name)}>
              <PageIcon name={name} />
              <span>{name}</span>
            </button>
          )}
        </For>
        <Show when={appUpdate() || packageUpdates().length}>
          <p role="status">Updates are available in the Store</p>
        </Show>
        <Show when={watching()}>
          <p role="status">Clipboard history is on</p>
        </Show>
      </nav>
      <main>
        <header>
          <Show when={tool()}>{(shown) => <ToolBadge id={shown().id} category={shown().category} large />}</Show>
          <h1>{tool()?.name ?? page()}</h1>
          <Show when={toolId()}>
            {(id) => (
              <button class="favourite" aria-pressed={isFavourite(id())} onClick={() => toggleFavourite(id())}>
                <PageIcon name="Favourites" size={16} />
                {isFavourite(id()) ? "Remove from favourites" : "Add to favourites"}
              </button>
            )}
          </Show>
        </header>
        <div hidden={toolId() !== "images"}>
          <ImageTool />
        </div>
        <Show when={tool()?.form} keyed>
          {(form) => <FormToolView tool={form} />}
        </Show>
        <Show when={screens[toolId() ?? ""]} keyed>
          {(screen) => <Dynamic component={screen} />}
        </Show>
        <Show when={!toolId()}>
          <Show when={page() === "Home"}>
            <Show when={fileToOpen()}>{(path) => <FileTools path={path()} />}</Show>
            <Home onOpen={(id) => openTool(id)} onCategory={openPage} />
          </Show>
          <Show when={category()} keyed>
            {(name) => <CategoryTools category={name} onOpen={(id) => openTool(id)} />}
          </Show>
          <Show when={page() === "Settings"}>
            <div class="tool">
              <ThemeSetting />
              <label>
                <input type="checkbox" checked={checksUpdates()} onChange={(event) => saveChecksUpdates(event.target.checked)} />
                Look for updates once a day when UNIVERSAL starts. Nothing is installed without your click.
              </label>
            </div>
          </Show>
          <Show when={page() === "Store"}>
            <Store />
          </Show>
        </Show>
      </main>
    </>
  );
}

function ThemeSetting() {
  return (
    <fieldset>
      <legend>Theme</legend>
      <For each={themes}>
        {(option) => (
          <label>
            <input
              type="radio"
              name="theme"
              value={option}
              checked={theme() === option}
              onChange={() => chooseTheme(option)}
            />
            {themeLabels[option]}
          </label>
        )}
      </For>
    </fieldset>
  );
}
