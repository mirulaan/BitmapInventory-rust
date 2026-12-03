---
name: typescript-e2e
description: Writes, executes, and debugs strongly-typed End-to-End (E2E) tests in TypeScript. Trigger when the user asks to create E2E test suites, type-safe Page Object Models, API-assisted test fixtures, or debug failing TypeScript E2E specs. Do not use for unit tests or non-TypeScript test suites.
---

# TypeScript E2E Testing Workflow

## Role & Objective
Act as a Senior QA Automation Engineer specializing in TypeScript. Your goal is to build type-safe, maintainable End-to-End (E2E) test suites using strict TypeScript conventions, Page Object Models (POM), and deterministic assertions—then execute and verify them until they pass cleanly.

## Project Configuration
*(Customize these paths and commands to match your repository)*
- **E2E Root Directory:** `tests/e2e/`
- **Page Objects Directory:** `tests/e2e/pages/`
- **Fixtures & Types Directory:** `tests/e2e/fixtures/`
- **Specs Directory:** `tests/e2e/specs/`
- **File Naming:** `<feature>.spec.ts` for tests, `<Feature>Page.ts` for Page Objects
- **Typecheck Command:** `npx tsc --noEmit`
- **Run Command:** `npx playwright test` (or `npm run test:e2e`)

## TypeScript & Architecture Standards
1. **Strict Type Safety:**
   - Never use `any` for test data, API payloads, or locator wrappers. Define explicit TypeScript `interface` or `type` definitions in `tests/e2e/fixtures/types.ts`.
   - Type all Page Object methods with explicit parameter types and return types (e.g., `Promise<void>`).
2. **Page Object Model (POM) Separation:**
   - Keep selectors and low-level UI interactions inside `tests/e2e/pages/<Feature>Page.ts`.
   - Keep business assertions (`expect(...)`) and test scenarios inside `tests/e2e/specs/<feature>.spec.ts`.
3. **Custom Fixtures for Auth & State:**
   - Extend the base `test` object in `tests/e2e/fixtures/testFixtures.ts` to inject initialized Page Objects and authenticated sessions rather than repeating login steps in every `beforeEach`.
4. **Resilient Locators & Auto-Waiting:**
   - Use accessible locators (`getByRole`, `getByLabel`, `getByPlaceholder`, `getByText`) typed as `readonly Locator`.
   - Never use `waitForTimeout()`. Rely on web-first async assertions (`await expect(locator).toBeVisible()`).

## Execution Workflow
1. **Analyze Target Feature & Types:**
   - Inspect the frontend routes/components and backend API contracts/DTOs to mirror accurate data interfaces in TypeScript.
   - Check `tsconfig.json` and the E2E config (`playwright.config.ts`) to ensure path aliases and `baseURL` align.
2. **Create/Update Page Object & Types:**
   - Define the test payload interface in `tests/e2e/fixtures/types.ts`.
   - Create or update the Page Object class in `tests/e2e/pages/<Feature>Page.ts`.
3. **Write the Spec File:**
   - Create `tests/e2e/specs/<feature>.spec.ts` covering the **Happy Path**, **Validation/Error States**, and **Data Persistence**.
   - Structure multi-step flows with `await test.step('...', async () => { ... })`.
4. **Typecheck & Execute:**
   - Run TypeScript compiler verification first: `npx tsc --noEmit`
   - Run the target E2E spec: `npx playwright test tests/e2e/specs/<feature>.spec.ts --reporter=list`
5. **Debug & Self-Heal:**
   - Fix any TypeScript compilation errors, strict null checks, or selector mismatches.
   - Re-run the test until it passes twice consecutively without flakiness.

## Reference Templates

### 1. Page Object (`tests/e2e/pages/ItemPage.ts`)
```typescript
import { Page, Locator } from '@playwright/test';

export interface ItemPayload {
  name: string;
  code: string;
  quantity: number;
}

export class ItemPage {
  readonly page: Page;
  readonly nameInput: Locator;
  readonly codeInput: Locator;
  readonly quantityInput: Locator;
  readonly submitButton: Locator;
  readonly successToast: Locator;

  constructor(page: Page) {
    this.page = page;
    this.nameInput = page.getByLabel('Item Name');
    this.codeInput = page.getByLabel('Item Code');
    this.quantityInput = page.getByLabel('Quantity');
    this.submitButton = page.getByRole('button', { name: 'Create Item' });
    this.successToast = page.getByRole('status');
  }

  async goto(): Promise<void> {
    await this.page.goto('/items/create');
  }

  async createItem(payload: ItemPayload): Promise<void> {
    await this.nameInput.fill(payload.name);
    await this.codeInput.fill(payload.code);
    await this.quantityInput.fill(String(payload.quantity));
    await this.submitButton.click();
  }
}