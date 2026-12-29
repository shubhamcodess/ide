package customers

class CustomerSearch(private val repository: CustomerRepository) {
    fun byName(text: String, limit: Int = 10): List<Customer> =
        repository.each().filter { it.name.contains(text, ignoreCase = true) }.take(limit).toList()
}
