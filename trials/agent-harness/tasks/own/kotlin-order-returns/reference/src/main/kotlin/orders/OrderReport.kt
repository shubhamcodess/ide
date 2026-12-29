package orders

data class Summary(val open: Int, val done: Int, val cancelled: Int, val revenue: Long, val returned: Int = 0)

object OrderReport {
    fun summary(orders: List<Order>): Summary {
        fun count(vararg s: OrderStatus) = orders.count { it.status in s }
        return Summary(
            count(OrderStatus.NEW, OrderStatus.PAID, OrderStatus.SHIPPED),
            count(OrderStatus.DELIVERED, OrderStatus.RETURN_REQUESTED),
            count(OrderStatus.CANCELLED),
            orders.filter { it.status !in setOf(OrderStatus.NEW, OrderStatus.CANCELLED, OrderStatus.RETURNED) }.sumOf { it.cents },
            count(OrderStatus.RETURNED),
        )
    }
}
