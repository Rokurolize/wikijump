import {
  expect,
  installNativeEventListenerProbe,
  test,
  waitForNativeEventListener
} from "./hermetic-playwright"

const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}
const APP_URL = `http://localhost:${process.env.PLAYWRIGHT_APP_PORT ?? "4173"}`
const FIXTURE_URL = `http://127.0.0.1:${process.env.PLAYWRIGHT_FIXTURE_PORT ?? "42747"}`

async function setChallengeRequired(
  request: import("@playwright/test").APIRequestContext,
  enabled: boolean
) {
  const response = await request.get(
    `${FIXTURE_URL}/set-registration-challenge-required?value=${enabled ? "1" : "0"}`
  )
  expect(response.ok()).toBeTruthy()
}

async function userCreateRequests(request: import("@playwright/test").APIRequestContext) {
  const response = await request.get(`${FIXTURE_URL}/last-user-create-requests`)
  expect(response.ok()).toBeTruthy()
  return response.json()
}

async function fillRegistration(page: import("@playwright/test").Page, suffix: string) {
  await page.locator("#username").fill(`fixture-challenge-${suffix}`)
  await page
    .locator("#register .email")
    .fill(`fixture-challenge-${suffix}@example.invalid`)
  await page.locator("#register .auth-password").fill("Good-fixture-password-2026")
  await page.locator(".confirm-password").fill("Good-fixture-password-2026")
  await page.locator("#locale").selectOption(["en"])
}

async function challengeToken(page: import("@playwright/test").Page) {
  return page.locator('input[name="challengeToken"]').inputValue()
}

test.afterEach(async ({ request }) => {
  await setChallengeRequired(request, false)
  await request.get(`${FIXTURE_URL}/last-user-create-requests`)
  await request.get(`${FIXTURE_URL}/last-email-verify-issue-requests`)
})

test("human-shaped browser registration succeeds through the arithmetic challenge", async ({
  page,
  request
}) => {
  await installNativeEventListenerProbe(page)
  await setChallengeRequired(request, true)
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.goto(`${APP_URL}/-/register`)

  const responseInput = page.locator("#register-challenge-response")
  await expect(responseInput).toBeVisible()
  await expect(responseInput).toHaveAttribute("inputmode", "numeric")
  await expect(responseInput).toHaveAttribute(
    "aria-describedby",
    "register-challenge-prompt"
  )
  await expect(page.locator('input[name="challengeToken"]')).not.toHaveValue("")

  await fillRegistration(page, "success")
  await responseInput.fill("41")
  await waitForNativeEventListener(page, "#register", "submit")
  await page.locator("#register .button-create").click()

  await expect(page.getByRole("status")).toContainText("register.toast")
  const creates = await userCreateRequests(request)
  expect(creates).toHaveLength(1)
  expect(creates[0].name).toBe("fixture-challenge-success")
  expect(creates[0].has_registration_proof).toBe(true)
})

test("challenge reload is keyboard operable and preserves non-secret fields", async ({
  page,
  request
}) => {
  await installNativeEventListenerProbe(page)
  await setChallengeRequired(request, true)
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.goto(`${APP_URL}/-/register`)
  await fillRegistration(page, "reload")

  const initialToken = await challengeToken(page)
  const reloadButton = page.locator("#register-challenge-reload")
  await expect(reloadButton).toBeVisible()
  await expect(reloadButton).toContainText("register.challenge-reload")
  await reloadButton.focus()
  await expect(reloadButton).toBeFocused()
  await waitForNativeEventListener(page, "#register", "submit")
  await page.keyboard.press("Enter")

  await expect(page.locator('input[name="challengeToken"]')).not.toHaveValue(initialToken)
  const reloadedToken = await challengeToken(page)
  expect(reloadedToken).not.toBe("")
  await expect(page.locator("#username")).toHaveValue("fixture-challenge-reload")
  await expect(page.locator("#register .email")).toHaveValue(
    "fixture-challenge-reload@example.invalid"
  )
  expect(await page.locator("#locale").inputValue()).toBe("en")
  await expect(page.locator("#register .auth-password")).toHaveValue("")
  await expect(page.locator(".confirm-password")).toHaveValue("")
  await expect(page.locator("#register-challenge-response")).toHaveValue("")
  expect(await userCreateRequests(request)).toEqual([])

  await page.locator("#register .auth-password").fill("Good-fixture-password-2026")
  await page.locator(".confirm-password").fill("Good-fixture-password-2026")
  await page.locator("#register-challenge-response").fill("41")
  await waitForNativeEventListener(page, "#register", "submit")
  await page.locator("#register-challenge-response").press("Enter")

  await expect(page.getByRole("status")).toContainText("register.toast")
  const creates = await userCreateRequests(request)
  expect(creates).toHaveLength(1)
  expect(creates[0].name).toBe("fixture-challenge-reload")
  expect(creates[0].has_registration_proof).toBe(true)
})

test("a native challenge reload preserves non-secret fields without JavaScript", async ({
  browser,
  request
}) => {
  await setChallengeRequired(request, true)
  const context = await browser.newContext({ javaScriptEnabled: false })
  try {
    const page = await context.newPage()
    await page.setExtraHTTPHeaders(SITE_HEADERS)
    await page.goto(`${APP_URL}/-/register`)
    await fillRegistration(page, "native-reload")
    await page.locator("#register-challenge-response").fill("0")

    const initialToken = await challengeToken(page)
    await page.locator("#register-challenge-reload").click()

    await expect(page.locator('input[name="challengeToken"]')).not.toHaveValue(
      initialToken
    )
    expect(await challengeToken(page)).not.toBe("")
    await expect(page.locator("#username")).toHaveValue("fixture-challenge-native-reload")
    await expect(page.locator("#register .email")).toHaveValue(
      "fixture-challenge-native-reload@example.invalid"
    )
    expect(await page.locator("#locale").inputValue()).toBe("en")
    await expect(page.locator("#register .auth-password")).toHaveValue("")
    await expect(page.locator(".confirm-password")).toHaveValue("")
    await expect(page.locator("#register-challenge-response")).toHaveValue("")
    expect(await userCreateRequests(request)).toEqual([])
  } finally {
    await context.close()
  }
})

test("invalid replayed and expired challenges fail and every retry carries a fresh token", async ({
  page,
  request
}) => {
  await installNativeEventListenerProbe(page)
  await setChallengeRequired(request, true)
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.goto(`${APP_URL}/-/register`)
  await fillRegistration(page, "retry")

  const invalidToken = await challengeToken(page)
  await page.locator("#register-challenge-response").fill("0")
  await waitForNativeEventListener(page, "#register", "submit")
  await page.locator("#register .button-create").click()
  await expect(page.locator("#register-challenge-failure")).toContainText(
    "register.failure-retry"
  )
  const afterInvalidToken = await challengeToken(page)
  expect(afterInvalidToken).not.toBe(invalidToken)
  expect(afterInvalidToken).not.toBe("")
  expect(await userCreateRequests(request)).toEqual([])

  await page.goto(`${APP_URL}/-/register`)
  await fillRegistration(page, "consumed")
  const consumedToken = await challengeToken(page)
  await page.locator("#register-challenge-response").fill("41")
  await waitForNativeEventListener(page, "#register", "submit")
  await page.locator("#register .button-create").click()
  await expect(page.getByRole("status")).toContainText("register.toast")
  expect(await userCreateRequests(request)).toHaveLength(1)

  await page.goto(`${APP_URL}/-/register`)
  await fillRegistration(page, "replay")
  await waitForNativeEventListener(page, "#register", "submit")
  await page.locator("#register-challenge-response").fill("41")
  await page.locator('input[name="challengeToken"]').evaluate((input, token) => {
    ;(input as HTMLInputElement).value = token
  }, consumedToken)
  await page.locator("#register .button-create").click()
  await expect(page.locator("#register-challenge-failure")).toContainText(
    "register.failure-retry"
  )
  expect(await userCreateRequests(request)).toEqual([])

  await page.goto(`${APP_URL}/-/register`)
  await fillRegistration(page, "expired")
  const expiringToken = await challengeToken(page)
  const expire = await request.get(
    `${FIXTURE_URL}/expire-registration-challenge?token=${encodeURIComponent(expiringToken)}`
  )
  expect((await expire.json()).expired).toBe(true)
  await page.locator("#register-challenge-response").fill("41")
  await waitForNativeEventListener(page, "#register", "submit")
  await page.locator("#register .button-create").click()
  await expect(page.locator("#register-challenge-failure")).toContainText(
    "register.failure-retry"
  )
  const replacementToken = await challengeToken(page)
  expect(replacementToken).not.toBe(expiringToken)
  expect(replacementToken).not.toBe("")
  expect(await userCreateRequests(request)).toEqual([])
})

test("challenge honeypot and rate-limit retries expose the same visible failure state", async ({
  page,
  request
}) => {
  await installNativeEventListenerProbe(page)
  await setChallengeRequired(request, true)
  await page.setExtraHTTPHeaders(SITE_HEADERS)

  const visibleStates: string[] = []
  const submitAndRecord = async () => {
    await waitForNativeEventListener(page, "#register", "submit")
    await page.locator("#register .button-create").click()
    await expect(page.locator("#register-challenge-failure")).toContainText(
      "register.failure-retry"
    )
    await expect(page.locator("#modal-message")).toHaveCount(0)
    visibleStates.push(
      JSON.stringify({
        failureText: await page.locator("#register-challenge-failure").textContent(),
        hasModal: (await page.locator("#modal-message").count()) > 0,
        passwordValue: await page.locator("#register .auth-password").inputValue()
      })
    )
  }

  await page.goto(`${APP_URL}/-/register`)
  await fillRegistration(page, "oracle-challenge")
  await page.locator("#register-challenge-response").fill("0")
  await submitAndRecord()

  await page.goto(`${APP_URL}/-/register`)
  await fillRegistration(page, "oracle-honeypot")
  await page.locator("#register-challenge-response").fill("41")
  await page.locator('input[name="leaveBlank"]').evaluate((input) => {
    ;(input as HTMLInputElement).checked = true
  })
  await submitAndRecord()
  const reusableToken = await challengeToken(page)
  await page.locator('input[name="leaveBlank"]').evaluate((input) => {
    ;(input as HTMLInputElement).checked = false
  })

  await request.get(`${FIXTURE_URL}/set-next-user-create-error?code=1203&message=rate`)
  await page.locator('input[name="challengeToken"]').evaluate((input, token) => {
    ;(input as HTMLInputElement).value = token
  }, reusableToken)
  await page.locator("#register-challenge-response").fill("41")
  await submitAndRecord()

  expect(visibleStates[1]).toBe(visibleStates[0])
  expect(visibleStates[2]).toBe(visibleStates[0])
  expect(await userCreateRequests(request)).toEqual([])
})
