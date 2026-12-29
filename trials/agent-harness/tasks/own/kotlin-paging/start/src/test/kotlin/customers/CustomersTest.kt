package customers

import java.time.LocalDate
import org.assertj.core.api.Assertions.assertThat
import org.junit.jupiter.api.Test

class CustomersTest {
    private val day = LocalDate.of(1990, 5, 17)
    private fun filled(count: Int) = InMemoryCustomerRepository().apply {
        for (i in count downTo 1) save(Customer(i, "Name $i", "m$i@example.org", day))
    }

    @Test
    fun `pages come in the order of the id`() {
        val page = filled(5).find(PageRequest(1, 2))
        assertThat(page.items.map { it.id }).containsExactly(3, 4)
        assertThat(page.total).isEqualTo(5)
        assertThat(page.hasNext).isTrue()
    }

    @Test
    fun `the export has everybody`() {
        assertThat(CustomerExport(filled(250)).csv().trim().lines()).hasSize(251)
    }

    @Test
    fun `mails for the birthday`() {
        val sent = mutableListOf<String>()
        assertThat(BirthdayJob(filled(130)) { to, _ -> sent.add(to) }.run(LocalDate.of(2026, 5, 17))).isEqualTo(130)
        assertThat(sent).hasSize(130)
    }
}
