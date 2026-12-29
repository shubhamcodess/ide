package customers

import java.time.LocalDate

data class Customer(val id: Int, val name: String, val mail: String?, val born: LocalDate)

interface CustomerRepository {
    fun findAll(): List<Customer>
    fun save(customer: Customer)
}

class InMemoryCustomerRepository : CustomerRepository {
    private val rows = LinkedHashMap<Int, Customer>()

    override fun findAll(): List<Customer> = rows.values.toList()

    override fun save(customer: Customer) {
        rows[customer.id] = customer
    }
}
