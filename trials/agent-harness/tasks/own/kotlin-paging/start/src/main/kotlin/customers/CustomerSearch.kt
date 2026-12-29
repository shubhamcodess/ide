package customers

class CustomerSearch(private val repository: CustomerRepository) {
    /** The first [limit] customers, by id, whose name contains the text. */
    fun byName(text: String, limit: Int = 10): List<Customer> =
        repository.findAll().sortedBy { it.id }.filter { it.name.contains(text, ignoreCase = true) }.take(limit)
}
