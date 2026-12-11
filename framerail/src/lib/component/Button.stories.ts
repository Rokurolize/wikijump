import Button from "./Button.svelte"

export interface StoryMeta<TComponent> {
  title: string
  component: TComponent
  tags?: string[]
  args?: Record<string, unknown>
}

export interface StoryObj {
  args?: Record<string, unknown>
}

const meta: StoryMeta<typeof Button> = {
  title: "Components/Button",
  component: Button,
  tags: ["autodocs"]
}

export default meta

export const Primary: StoryObj = {
  args: {
    type: "button"
  }
}

export const Disabled: StoryObj = {
  args: {
    type: "button",
    disabled: true
  }
}
