package customers

import java.time.LocalDate

data class Customer(val id: Int, val name: String, val mail: String?, val born: LocalDate)

data class PageRequest(val number: Int, val size: Int) {
    init {
        require(number >= 0) { "number" }
        require(size in 1..500) { "size" }
    }
}

data class Page<T>(val items: List<T>, val total: Int, val hasNext: Boolean)

interface CustomerRepository {
    fun find(page: PageRequest): Page<Customer>
    fun save(customer: Customer)
}

internal fun CustomerRepository.each(): Sequence<Customer> = sequence {
    var number = 0
    do {
        val page = find(PageRequest(number++, 100))
        yieldAll(page.items)
    } while (page.hasNext)
}

class InMemoryCustomerRepository : CustomerRepository {
    private val rows = java.util.TreeMap<Int, Customer>()

    override fun find(page: PageRequest): Page<Customer> {
        val from = page.number.toLong() * page.size
        val items = if (from >= rows.size) emptyList() else rows.values.drop(from.toInt()).take(page.size)
        return Page(items, rows.size, from + page.size < rows.size)
    }

    override fun save(customer: Customer) {
        rows[customer.id] = customer
    }
}
