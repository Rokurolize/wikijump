export interface StorybookPreview {
  parameters: {
    controls: {
      matchers: {
        color: RegExp
        date: RegExp
      }
    }
    layout: "centered" | "fullscreen" | "padded"
  }
}

const preview: StorybookPreview = {
  parameters: {
    controls: {
      matchers: {
        color: /(background|color)$/i,
        date: /Date$/i
      }
    },
    layout: "padded"
  }
}

export default preview
