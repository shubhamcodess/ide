// Writes orders.json: the project the trial pretends, and the 60 orders to read (northstar U7m).
import { writeFileSync } from "node:fs";
const j = (m, p, names) => names.map((n) => `microservices/${m}/src/main/java/shop/${p}/${n}.java`);
const k = (m, p, names) => names.map((n) => `microservices/${m}/src/main/kotlin/shop/${p}/${n}.kt`);
const files = [
  "README.md", "docker-compose.yml", "docs/architecture.md", "docs/release-notes.md",
  "scripts/start-local.sh", "libraries/common-events/pom.xml",
  "libraries/common-events/src/main/java/shop/events/PaymentReceived.java",
  "libraries/common-events/src/main/java/shop/events/OrderPlaced.java",
  "microservices/order-service/pom.xml", "microservices/order-service/Dockerfile",
  "microservices/order-service/src/main/resources/application.yaml",
  "microservices/order-service/src/main/resources/logback.xml",
  ...j("order-service", "order", ["OrderService", "OrderController", "OrderRepository", "OrderMapper", "DiscountCalculator", "OrderApplication"]),
  "microservices/order-service/src/test/java/shop/order/OrderServiceTest.java",
  "microservices/billing/build.gradle.kts", "microservices/billing/src/main/resources/application.yaml",
  ...k("billing", "billing", ["InvoiceRepository", "InvoiceService", "TaxRules", "RefundHandler", "BillingConfiguration"]),
  "microservices/billing/src/test/kotlin/shop/billing/RefundHandlerTest.kt",
  "microservices/warehouse/pom.xml",
  ...j("warehouse", "warehouse", ["StockLevel", "WarehouseController", "ShipmentPlanner", "KafkaStockListener"]),
  "microservices/customer-profile/build.gradle.kts",
  ...k("customer-profile", "customer", ["CustomerProfile", "AddressValidator", "LoyaltyPoints"]),
];
const O = "microservices/order-service/src/main/java/shop/order";
const B = "microservices/billing/src/main/kotlin/shop/billing";
const W = "microservices/warehouse/src/main/java/shop/warehouse";
const C = "microservices/customer-profile/src/main/kotlin/shop/customer";
const M = { open: ["microservices"] };
const up = (d) => d.split("/").map((_, i, a) => a.slice(0, i + 1).join("/"));
const inO = { open: up(O) }, inB = { open: up(B) };
const orders = [
  // Panels, scrolling, lines, back and forward.
  ["Open the files panel.", ["panel files"]],
  ["Show the terminal.", ["panel terminal"]],
  ["Close the terminal.", ["hide terminal"]],
  ["Open the problems panel.", ["panel problems"]],
  ["Show the structure.", ["panel structure"]],
  ["Open the git changes.", ["panel changes"]],
  ["Scroll down.", ["scroll down"]],
  ["Scroll up a little.", ["scroll up"]],
  ["Scroll to the bottom.", ["scroll bottom"]],
  ["Go to the top.", ["scroll top"]],
  ["Scroll the files down.", ["scroll files down"]],
  ["Go to line thirty.", ["line 30"]],
  ["Go to line one hundred and five.", ["line 105"]],
  ["Line forty two.", ["line 42"]],
  ["Jump to line two hundred eighteen.", ["line 218"]],
  ["Go back.", ["back"]],
  ["Go forward.", ["forward"]],
  ["Undo that.", ["undo"]],
  // The tree.
  ["Go to the microservices folder.", ["folder microservices"]],
  ["Expand it.", ["expand microservices"], { on: "microservices" }],
  ["Expand the billing folder.", ["expand microservices/billing"], M],
  ["Collapse the microservices folder.", ["collapse microservices"], M],
  ["Open the warehouse folder.", ["expand microservices/warehouse"], M],
  ["Go to the customer profile folder.", ["folder microservices/customer-profile"], M],
  ["Expand the libraries folder.", ["expand libraries"]],
  ["Collapse it.", ["collapse docs"], { open: ["docs"], on: "docs" }],
  // Files and classes by name: twenty.
  ["Open order service.", [`file ${O}/OrderService.java`]],
  ["Open the order controller.", [`file ${O}/OrderController.java`]],
  ["Open invoice repository.", [`file ${B}/InvoiceRepository.kt`]],
  ["Go to the discount calculator class.", [`file ${O}/DiscountCalculator.java`]],
  ["Open refund handler.", [`file ${B}/RefundHandler.kt`]],
  ["Show the tax rules file.", [`file ${B}/TaxRules.kt`]],
  ["Open the warehouse controller.", [`file ${W}/WarehouseController.java`]],
  ["Open Kafka stock listener.", [`file ${W}/KafkaStockListener.java`]],
  ["Open shipment planner.", [`file ${W}/ShipmentPlanner.java`]],
  ["Open the address validator.", [`file ${C}/AddressValidator.kt`]],
  ["Open the class loyalty points.", [`file ${C}/LoyaltyPoints.kt`]],
  ["Open order repository dot java.", [`file ${O}/OrderRepository.java`]],
  ["Open the order service test.", ["file microservices/order-service/src/test/java/shop/order/OrderServiceTest.java"]],
  ["Open the Kotlin file billing configuration.", [`file ${B}/BillingConfiguration.kt`]],
  ["Open payment received.", ["file libraries/common-events/src/main/java/shop/events/PaymentReceived.java"]],
  ["Open the application yaml in the billing folder.", ["file microservices/billing/src/main/resources/application.yaml"]],
  ["Open docker compose.", ["file docker-compose.yml"]],
  ["Open the architecture file.", ["file docs/architecture.md"]],
  ["Go to stock level.", [`file ${W}/StockLevel.java`]],
  ["Open this Kotlin file.", [`file ${B}/TaxRules.kt`], { ...inB, on: `${B}/TaxRules.kt` }],
  // The agent.
  ["Open the agent panel.", ["agent"]],
  ["Click the mic.", ["talk"]],
  ["Send.", ["send"]],
  ["Search for refund.", ["find refund"]],
  ["Number two.", [`pick ${O}/OrderMapper.java`], { ...inO, choices: [`${O}/OrderService.java`, `${O}/OrderMapper.java`] }],
  // Several steps in one breath.
  ["Open the files panel, then scroll down.", ["panel files", "scroll down"]],
  ["Go to the microservices folder and expand it.", ["folder microservices", "expand microservices"]],
  ["Open order service and go to line thirty.", [`file ${O}/OrderService.java`, "line 30"]],
  ["Open the agent panel and click the mic.", ["agent", "talk"]],
  ["Expand billing and open the invoice service.", ["expand microservices/billing", `file ${B}/InvoiceService.kt`], M],
  ["Open refund handler, go to line twelve.", [`file ${B}/RefundHandler.kt`, "line 12"]],
  ["Go back and scroll to the top.", ["back", "scroll top"]],
  ["Close the terminal and open order mapper.", ["hide terminal", `file ${O}/OrderMapper.java`]],
  ["Go to the libraries folder, expand it, scroll down.", ["folder libraries", "expand libraries", "scroll down"]],
].map(([read, want, at], i) => ({ id: String(i + 1).padStart(2, "0"), read, want, ...(at ? { at } : {}) }));
if (orders.length !== 60) throw new Error(`${orders.length} orders`);
for (const p of orders.flatMap((o) => o.want).map((w) => w.split(" ")[1] ?? "").filter((p) => /\.\w+$/.test(p)))
  if (!files.includes(p)) throw new Error(`no file ${p}`);
writeFileSync(new URL("orders.json", import.meta.url), `${JSON.stringify({ files, orders }, null, 1)}\n`);
