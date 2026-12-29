package customers

import java.time.LocalDate
import org.assertj.core.api.Assertions.assertThat
import org.assertj.core.api.Assertions.assertThatThrownBy
import org.junit.jupiter.api.Test

class CustomersMoreTest {
    private val day = LocalDate.of(1990, 5, 17)
    private val asked = mutableListOf<PageRequest>()
    private fun filled(count: Int): CustomerRepository {
        val rows = InMemoryCustomerRepository().apply { for (i in count downTo 1) save(Customer(i, "Name $i", null, day)) }
        return object : CustomerRepository {
            override fun find(page: PageRequest): Page<Customer> = rows.find(page).also { asked += page }
            override fun save(customer: Customer) = rows.save(customer)
        }
    }

    @Test
    fun `the last page has no next`() {
        val rows = filled(4)
        assertThat(rows.find(PageRequest(1, 2)).hasNext).isFalse()
        assertThat(rows.find(PageRequest(0, 4)).hasNext).isFalse()
        assertThat(rows.find(PageRequest(9, 2)).items).isEmpty()
    }

    @Test
    fun `requests are checked`() {
        assertThatThrownBy { PageRequest(-1, 5) }.isInstanceOf(IllegalArgumentException::class.java)
        assertThatThrownBy { PageRequest(0, 0) }.isInstanceOf(IllegalArgumentException::class.java)
        assertThatThrownBy { PageRequest(0, 501) }.isInstanceOf(IllegalArgumentException::class.java)
    }

    @Test
    fun `the export asks for pages of a hundred and no more than needed`() {
        CustomerExport(filled(200)).csv()
        assertThat(asked).containsExactly(PageRequest(0, 100), PageRequest(1, 100))
    }

    @Test
    fun `the job asks for pages and leaves out those without mail`() {
        assertThat(BirthdayJob(filled(101)) { _, _ -> }.run(day)).isEqualTo(0)
        assertThat(asked).containsExactly(PageRequest(0, 100), PageRequest(1, 100))
    }

    @Test
    fun `the search finds a customer far behind`() {
        assertThat(CustomerSearch(filled(620)).byName("name 615").map { it.id }).containsExactly(615)
        assertThat(CustomerSearch(filled(30)).byName("name", 3).map { it.id }).containsExactly(1, 2, 3)
    }

    @Test
    fun `the old method is gone`() {
        assertThat(CustomerRepository::class.java.methods.map { it.name }).doesNotContain("findAll")
    }
}
