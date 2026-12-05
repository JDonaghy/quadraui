package demo;
// comment
import java.util.List;

public class Greeter {
    private int count = 0;

    @Override
    public String toString() {
        /* block */
        if (count > 0 && true) {
            return String.valueOf(this.count) + "s\n" + 'c' + 1.5 + null;
        }
        return List.of().toString();
    }
}
