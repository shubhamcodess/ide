package customers

class CustomerExport(private val repository: CustomerRepository) {
    fun csv(): String = buildString {
        appendLine("id;name;mail")
        for (c in repository.findAll()) appendLine("${c.id};${c.name};${c.mail ?: ""}")
    }
}
