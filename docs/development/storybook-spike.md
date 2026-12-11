# Storybook Spike for Framerail UI Components

Storybook (`@storybook/sveltekit`) integrates with Framerail's Vite 8 and Svelte 5 stack via `.storybook/main.ts` and `.storybook/preview.ts` using CSF3 `.stories.ts` files under `framerail/src/lib/component/`.

For lightweight in-app component documentation and interactive prop inspection without running a separate Storybook dev server, Framerail also provides the `<Showcase>` Svelte component (`framerail/src/lib/component/showcase/Showcase.svelte`) paired with the `?docs` Vite plugin. Browser-level regression testing remains on Playwright.
