import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.lang.reflect.InvocationTargetException;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

// Keep the Minecraft token out of the OS command line and sun.java.command.
public final class TwilightSession {
    public static void main(String[] args) throws Throwable {
        String token = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8)).readLine();
        if (token == null || token.isEmpty()) {
            throw new IllegalStateException("Missing Minecraft session");
        }
        String[] game = Arrays.copyOfRange(args, 1, args.length + 2);
        game[game.length - 2] = "--accessToken";
        game[game.length - 1] = token;
        try {
            Class.forName(args[0]).getMethod("main", String[].class).invoke(null, (Object) game);
        } catch (InvocationTargetException ex) {
            throw ex.getCause();
        }
    }
}
