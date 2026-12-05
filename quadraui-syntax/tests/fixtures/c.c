#include <stdio.h>
#define MAX 10

/* comment */
struct node { int value; };

static int add(int a, int b) {
    return a + b;
}

int main(void) {
    struct node n = { .value = 1 };
    for (int i = 0; i < MAX; i++) {
        printf("%d\n", add(n.value, 'c'));
    }
    return 0;
}
