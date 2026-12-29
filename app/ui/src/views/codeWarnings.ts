export interface Warned {
  id: string;
  title: string;
  says: string;
  usual: string;
}
/** What the Java compiler can warn about; the daemon knows the same names (`style.rs`). */
export const WARNINGS: Warned[] = [
  { id: "unused_import", title: "Import that is not used", says: "", usual: "warning" },
  { id: "unused_local", title: "Variable that is not used", says: "", usual: "warning" },
  {
    id: "unused_private",
    title: "Private member that is not used",
    says: "Fields, methods and classes.",
    usual: "warning",
  },
  { id: "unused_parameter", title: "Parameter that is not used", says: "", usual: "not shown" },
  { id: "dead_code", title: "Code that never runs", says: "", usual: "warning" },
  { id: "deprecated", title: "Use of something deprecated", says: "", usual: "warning" },
  {
    id: "not_closed",
    title: "Resource that is not closed",
    says: "Streams, connections and the like.",
    usual: "warning",
  },
  {
    id: "null_use",
    title: "Use of a value that may be null",
    says: "As far as one method shows it.",
    usual: "warning or not shown",
  },
  {
    id: "raw_type",
    title: "Generic type without its type",
    says: "List in place of List<Order>.",
    usual: "warning",
  },
  { id: "unchecked", title: "Unchecked conversion", says: "", usual: "warning" },
  { id: "missing_override", title: "Missing @Override", says: "", usual: "not shown" },
  { id: "fall_through", title: "Case that falls through", says: "", usual: "not shown" },
  {
    id: "missing_case",
    title: "Switch without every case of an enum",
    says: "",
    usual: "warning",
  },
  { id: "empty_block", title: "Empty block without a comment", says: "", usual: "not shown" },
  { id: "hidden_field", title: "Name that hides a field", says: "", usual: "not shown" },
  { id: "needless_cast", title: "Cast that is not needed", says: "", usual: "not shown" },
  { id: "no_effect", title: "Assignment without effect", says: "x = x", usual: "warning" },
  {
    id: "equals_without_hash",
    title: "equals() without hashCode()",
    says: "",
    usual: "not shown",
  },
];
/** The same for Kotlin, whose compiler has other names. */
export const KOTLIN_WARNINGS: Warned[] = [
  {
    id: "deprecated",
    title: "Use of something deprecated",
    says: "Of Kotlin and of Java.",
    usual: "warning",
  },
  { id: "unchecked", title: "Unchecked cast", says: "List<*> as List<Order>", usual: "warning" },
  {
    id: "needless_cast",
    title: "Cast or type check that is not needed",
    says: "",
    usual: "warning",
  },
  {
    id: "always_same",
    title: "Condition that is always true or false",
    says: "",
    usual: "warning",
  },
  {
    id: "needless_null",
    title: "Null check that is not needed",
    says: "?., ?: and !! on what is never null.",
    usual: "warning",
  },
  {
    id: "java_type",
    title: "Java type in place of the Kotlin one",
    says: "java.lang.Integer in place of Int.",
    usual: "warning",
  },
  { id: "needless_else", title: "else where every case is there", says: "", usual: "warning" },
  { id: "no_effect", title: "Expression without effect", says: "", usual: "warning" },
  { id: "empty_block", title: "Empty block without a comment", says: "", usual: "warning" },
  {
    id: "deprecated_alone",
    title: "@Deprecated without what to use instead",
    says: "",
    usual: "warning",
  },
];
