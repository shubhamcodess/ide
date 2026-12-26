/** Which files hold requests, and which may describe an API: known before their helpers load. */
export const isHttp = (path: string) => /\.(http|rest)$/i.test(path);
/** An OpenAPI or Swagger description says so in its first lines. */
export const isApi = (path: string, text: string) =>
  /\.(ya?ml|json|openapi)$/i.test(path) &&
  /^\s*["']?(openapi|swagger)["']?\s*:\s*["']?[23]/m.test(text.slice(0, 4000));
