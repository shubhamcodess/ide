package billing

import java.math.BigInteger
import kotlin.math.abs
import kotlin.math.sign

object Shares {
    fun split(amount: Money, weights: List<Int>): List<Money> {
        val total = weights.sumOf { it.toLong() }
        require(total > 0) { "no weights" }
        val exact = weights.map { BigInteger.valueOf(abs(amount.cents)) * BigInteger.valueOf(it.toLong()) }
        val parts = exact.map { (it / BigInteger.valueOf(total)).toLong() }.toMutableList()
        val left = abs(amount.cents) - parts.sum()
        exact.indices.sortedByDescending { exact[it].mod(BigInteger.valueOf(total)) }.take(left.toInt()).forEach { parts[it]++ }
        return parts.map { Money(it * amount.cents.sign, amount.currency) }
    }
}
