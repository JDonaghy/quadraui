using System;
// comment
namespace Demo
{
    public class Greeter
    {
        public string Name { get; set; }

        public void Greet(int times)
        {
            var msg = $"Hi {Name}";
            for (int i = 0; i < times; i++)
            {
                Console.WriteLine(msg + "\n" + 'c' + 1.5 + true + null);
            }
        }
    }
}
