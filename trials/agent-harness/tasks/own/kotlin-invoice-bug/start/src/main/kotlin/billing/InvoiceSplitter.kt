package billing

data class CostCentre(val code: String, val weight: Int)

data class Invoice(val number: String, val lines: List<InvoiceLine>) {
    val total: Money get() = lines.map { it.amount }.reduce(Money::plus)
}

data class InvoiceLine(val text: String, val amount: Money)

data class Posting(val invoice: String, val costCentre: String, val amount: Money)

class InvoiceSplitter(private val centres: List<CostCentre>) {
    /** One posting for each cost centre that gets something. */
    fun split(invoice: Invoice): List<Posting> {
        val parts = Shares.split(invoice.total, centres.map { it.weight })
        return centres.zip(parts)
            .filter { (_, part) -> part.cents > 0 }
            .map { (centre, part) -> Posting(invoice.number, centre.code, part) }
    }
}
