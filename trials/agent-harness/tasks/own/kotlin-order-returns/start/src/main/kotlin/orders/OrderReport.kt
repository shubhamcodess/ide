package orders

data class Summary(val open: Int, val done: Int, val cancelled: Int, val revenue: Long)

object OrderReport {
    fun summary(orders: List<Order>): Summary {
        var open = 0
        var done = 0
        var cancelled = 0
        var revenue = 0L
        for (order in orders) {
            when (order.status) {
                OrderStatus.NEW -> open++
                OrderStatus.PAID, OrderStatus.SHIPPED -> {
                    open++
                    revenue += order.cents
                }
                OrderStatus.DELIVERED -> {
                    done++
                    revenue += order.cents
                }
                OrderStatus.CANCELLED -> cancelled++
            }
        }
        return Summary(open, done, cancelled, revenue)
    }
}
