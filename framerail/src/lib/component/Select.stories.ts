import Select from "./Select.svelte"
import type { StoryMeta, StoryObj } from "./Button.stories"

const meta: StoryMeta<typeof Select> = {
  title: "Components/Select",
  component: Select,
  tags: ["autodocs"]
}

export default meta

export const Default: StoryObj = {
  args: {
    options: ["Option A", "Option B", "Option C"]
  }
}
