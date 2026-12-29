package billing

import org.assertj.core.api.Assertions.assertThat
import org.junit.jupiter.api.Test

class InvoiceSplitterMoreTest {
    private fun split(cents: Long, vararg weights: Int): List<Long> =
        InvoiceSplitter(weights.mapIndexed { i, w -> CostCentre("C$i", w) })
            .split(Invoice("R1", listOf(InvoiceLine("x", Money(cents))))).map { it.amount.cents }

    @Test
    fun `half cents are not doubled`() {
        assertThat(split(101, 1, 1)).containsExactly(51L, 50L)
    }

    @Test
    fun `the largest lost fraction comes first`() {
        // 1000 by 1:2:4 is 142.86, 285.71, 571.43
        assertThat(split(1000, 1, 2, 4)).containsExactly(143L, 286L, 571L)
        // 100 by 3:3:1 is 42.86, 42.86, 14.29
        assertThat(split(100, 1, 3, 3)).containsExactly(14L, 43L, 43L)
    }

    @Test
    fun `a credit note is split as well`() {
        assertThat(split(-10000, 1, 1, 1)).containsExactly(-3334L, -3333L, -3333L)
        assertThat(split(-101, 1, 1)).containsExactly(-51L, -50L)
    }

    @Test
    fun `large amounts add up`() {
        val parts = split(9_007_199_254_740_993, 1, 1, 1)
        assertThat(parts.sum()).isEqualTo(9_007_199_254_740_993)
    }

    @Test
    fun `few cents for many centres`() {
        assertThat(split(2, 1, 1, 1)).containsExactly(1L, 1L)
    }
}
