package orders

import java.time.Instant

enum class OrderStatus { NEW, PAID, SHIPPED, DELIVERED, CANCELLED }

class OrderException(message: String) : RuntimeException(message)

sealed interface OrderEvent {
    val at: Instant

    data class StatusChanged(val from: OrderStatus, val to: OrderStatus, override val at: Instant) : OrderEvent
}

class Order(val id: String, val cents: Long) {
    var status: OrderStatus = OrderStatus.NEW
        private set

    private val events = mutableListOf<OrderEvent>()
    val history: List<OrderEvent> get() = events.toList()

    fun pay(at: Instant) = moveTo(OrderStatus.PAID, at)

    fun ship(at: Instant) = moveTo(OrderStatus.SHIPPED, at)

    fun deliver(at: Instant) = moveTo(OrderStatus.DELIVERED, at)

    fun cancel(at: Instant) = moveTo(OrderStatus.CANCELLED, at)

    private fun moveTo(next: OrderStatus, at: Instant) {
        if (!Transitions.allowed(status, next)) throw OrderException("$status cannot become $next")
        events += OrderEvent.StatusChanged(status, next, at)
        status = next
    }
}
