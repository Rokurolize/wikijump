export interface StorybookConfig {
  stories: string[]
  addons: string[]
  framework: {
    name: string
    options: Record<string, unknown>
  }
}

const config: StorybookConfig = {
  stories: ["../src/lib/component/**/*.stories.ts"],
  addons: ["@storybook/addon-essentials", "@storybook/addon-a11y"],
  framework: {
    name: "@storybook/sveltekit",
    options: {}
  }
}

export default config
