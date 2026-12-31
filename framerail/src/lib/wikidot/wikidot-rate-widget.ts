export const STAR_TITLES = ["Poor", "Fair", "Good", "Very Good", "Excellent"]

export const starAsset = (rating: number, index: number): string => {
  const threshold = index + 1
  const file =
    rating >= threshold
      ? "star-on.png"
      : rating >= threshold - 0.5
        ? "star-half.png"
        : "star-off.png"
  return `/common--images/jquery-raty/${file}`
}

export const updateWikidotRateWidget = (element: HTMLElement, score: unknown): void => {
  const widget = element.closest(".page-rate-widget-box, .page-rate-widget")
  const numericScore = Number(score)
  if (!widget || !Number.isFinite(numericScore)) return
  const points = widget.querySelector(".rate-points .number")
  if (points) {
    const baseScore = numericScore > 0 ? `+${numericScore}` : `${numericScore}`
    const niceEnabled =
      widget.querySelector(".rate-points")?.getAttribute("data-nice-easter-egg") === "1"
    points.textContent =
      niceEnabled && numericScore === 69 ? `${baseScore} (nice)` : baseScore
  }
  const stars = widget.querySelector(".page-rate-widget-start") as HTMLElement | null
  if (!stars) return
  stars.dataset.rating = `${numericScore}`
  const hiddenScore = stars.querySelector<HTMLInputElement>('input[name="score"]')
  if (hiddenScore) hiddenScore.value = `${numericScore}`
  for (const [index, image] of [...stars.querySelectorAll("img")].entries()) {
    image.src = starAsset(numericScore, index)
  }
}
