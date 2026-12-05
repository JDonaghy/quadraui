# comment
import os

@decorator
class Greeter:
    def greet(self, name, loud=False):
        """Docstring."""
        if loud and name is not None:
            return f"HELLO {name}!\n"
        return os.path.join("a", 'b') + str(42) + str(3.14)
