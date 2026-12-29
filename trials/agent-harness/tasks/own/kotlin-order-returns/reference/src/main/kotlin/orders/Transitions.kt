package orders

import orders.OrderStatus.*

internal object Transitions {
    private val table = mapOf(
        NEW to setOf(PAID, CANCELLED),
        PAID to setOf(SHIPPED, CANCELLED),
        SHIPPED to setOf(DELIVERED),
        DELIVERED to setOf(RETURN_REQUESTED),
        CANCELLED to emptySet(),
        RETURN_REQUESTED to setOf(RETURNED, DELIVERED),
        RETURNED to emptySet(),
    )

    fun allowed(from: OrderStatus, to: OrderStatus): Boolean = to in table.getValue(from)
}
